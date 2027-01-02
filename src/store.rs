//! The one database: every value the private view has read, kept for good.
//! The tables are described in `src/migrations/` and
//! `docs/database.md`.
use chrono::{DateTime, Duration, Utc};
use serde::Serialize;
use sqlx::{
    AssertSqlSafe, Connection, SqliteConnection, SqlitePool,
    sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions, SqliteSynchronous},
};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

/// Marks a file as this application's: "CtlR".
const APPLICATION_ID: i64 = 0x4374_6c52;
/// In order. A released one is never edited; a change is a new file.
const MIGRATIONS: &[&str] = &[
    include_str!("migrations/0001_initial.sql"),
    include_str!("migrations/0002_schema_migrations.sql"),
    include_str!("migrations/0003_observation_extrema.sql"),
    include_str!("migrations/0004_frequency_samples.sql"),
    include_str!("migrations/0005_grid_interval_provenance.sql"),
    include_str!("migrations/0006_direct_source_cooldowns.sql"),
    include_str!("migrations/0007_explorer_sort.sql"),
];
/// The first version that keeps a list of them.
const LISTED_FROM: i64 = 2;

#[derive(Debug, thiserror::Error)]
pub enum OpenError {
    #[error("the database file cannot be created or opened: {0}")]
    File(#[from] std::io::Error),
    #[error("the database file is not a Control Room database; it was left as it is")]
    Foreign,
    #[error("the database has an invalid schema version ({0}); it was left as it is")]
    InvalidVersion(i64),
    #[error("the database was written by a newer version (schema {0}); it was left as it is")]
    Newer(i64),
    #[error(
        "offline inspection requires the current schema; found schema {0}. The file was left as it is. Use an older image or explicitly migrate a backup copy"
    )]
    Older(i64),
    #[error("the database cannot be opened: {0}")]
    Sql(#[from] sqlx::Error),
}

/// What a value measures, and over what kind of period. Each has one unit per
/// source, except prices, which keep the currency they were set in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Measure {
    DayAheadPrice,
    /// Elexon's within-day index, not an auction price.
    MarketIndexPrice,
    ExchangeRate,
    PhysicalFlow,
    TransferCapacity,
    Load,
    /// What storage takes in, per type, which `Load` leaves out.
    StorageLoad,
    Generation,
    SettledGeneration,
    DailyConsumption,
    MonthlyConsumption,
    MonthlyProduction,
}
impl Measure {
    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::DayAheadPrice => "day_ahead_price",
            Self::MarketIndexPrice => "market_index_price",
            Self::ExchangeRate => "exchange_rate",
            Self::PhysicalFlow => "physical_flow",
            Self::TransferCapacity => "transfer_capacity",
            Self::Load => "load",
            Self::StorageLoad => "storage_load",
            Self::Generation => "generation",
            Self::SettledGeneration => "settled_generation",
            Self::DailyConsumption => "daily_consumption",
            Self::MonthlyConsumption => "monthly_consumption",
            Self::MonthlyProduction => "monthly_production",
        }
    }
}

/// Zones and borders are named as in `europe_catalog.json`.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Area {
    Zone(String),
    Country(String),
    /// Positive values go from the first to the second.
    Border(String, String),
    Currency(String),
}
impl Area {
    pub(crate) fn columns(&self) -> (&'static str, &str, &str) {
        match self {
            Self::Zone(id) => ("zone", id, ""),
            Self::Country(id) => ("country", id, ""),
            Self::Border(from, to) => ("border", from, to),
            Self::Currency(id) => ("currency", id, ""),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Key {
    pub measure: Measure,
    pub area: Area,
    /// Type of production or measure of capacity, else empty.
    pub variant: String,
    /// The provider's name in the rights register.
    pub source: &'static str,
    pub unit: &'static str,
}

/// A value and the time it applies to, `[start, end)`.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[cfg_attr(test, derive(utoipa::ToSchema))]
#[cfg_attr(test, schema(as = Interval))]
pub struct Value {
    /// The first moment that the value applies to.
    pub start: DateTime<Utc>,
    /// The first moment after `start` that it does not apply to.
    pub end: DateTime<Utc>,
    /// In the unit that the field holding the interval states. Zero is a real
    /// value; an interval that lacks a value is left out.
    pub value: f64,
    #[serde(skip)]
    pub estimated: bool,
    /// A retained legacy Grid interval whose original resolution is unknown.
    /// Raw inspection exposes it separately; normal reads exclude it.
    #[serde(skip)]
    pub(crate) legacy_unverified: bool,
}

/// A stored series, as found by [`Store::read`].
#[derive(Clone, Debug)]
pub struct Series {
    pub variant: String,
    pub source: String,
    pub unit: String,
    pub values: Vec<Value>,
}

impl Value {
    pub fn new(start: DateTime<Utc>, end: DateTime<Utc>, value: f64) -> Self {
        Self {
            start,
            end,
            value,
            estimated: false,
            legacy_unverified: false,
        }
    }
}

/// What there is to show of something. Values can be missing for a time also
/// when it is `ok`.
///
/// - `ok`: the last read succeeded.
/// - `stale`: the last read failed, wholly or in part, so some of what is shown
///   can be from an earlier one.
/// - `pending`: not read yet, or being read again for a missing value, so it is
///   worth waiting for.
/// - `unavailable`: no values, as the reads have failed or gave none, or none
///   that applies now.
/// - `none`: no source that is read has it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(utoipa::ToSchema))]
#[serde(rename_all = "lowercase")]
pub enum Status {
    Ok,
    Stale,
    Pending,
    Unavailable,
    None,
}

/// How the reads of a source have gone.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fetched {
    pub attempted: DateTime<Utc>,
    /// The latest answer, also an empty or a partial one.
    pub succeeded: Option<DateTime<Utc>>,
    /// The latest attempt failed, wholly or in part.
    pub failed: bool,
    /// One unbroken range that has been read.
    pub covered: Option<(DateTime<Utc>, DateTime<Utc>)>,
}

impl Fetched {
    /// Whether to read again: `ttl` after an answer, `retry` after a failure.
    /// A time ahead of the clock says nothing, so then too.
    pub fn due(this: Option<Self>, now: DateTime<Utc>, ttl: Duration, retry: Duration) -> bool {
        this.is_none_or(|f| f.left(now, ttl, retry).is_zero())
    }
    /// How long until it is to be read again.
    pub fn left(&self, now: DateTime<Utc>, ttl: Duration, retry: Duration) -> Duration {
        let wait = if self.failed { retry } else { ttl };
        if now < self.attempted {
            return Duration::zero();
        }
        (self.attempted + wait - now).max(Duration::zero())
    }
    pub fn status(this: Option<Self>) -> Status {
        match this {
            Some(f) if f.succeeded.is_none() => Status::Unavailable,
            Some(f) if f.failed => Status::Stale,
            Some(_) => Status::Ok,
            None => Status::Unavailable,
        }
    }
}

struct BackfillMarker {
    job: String,
    attempted_s: i64,
    succeeded_s: Option<i64>,
    failed: bool,
    covered_from_s: Option<i64>,
    covered_to_s: Option<i64>,
}

fn backfill_markers(rows: Vec<BackfillMarker>) -> Result<BTreeMap<String, Fetched>, sqlx::Error> {
    let mut states = BTreeMap::new();
    for row in rows {
        states.insert(
            row.job,
            Fetched {
                attempted: time(row.attempted_s)?,
                succeeded: row.succeeded_s.map(time).transpose()?,
                failed: row.failed,
                covered: row
                    .covered_from_s
                    .zip(row.covered_to_s)
                    .map(|(a, b)| Ok::<_, sqlx::Error>((time(a)?, time(b)?)))
                    .transpose()?,
            },
        );
    }
    Ok(states)
}

/// Explicit operational deadline for the direct supplemental flow source.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct CooldownRecord {
    pub not_before: DateTime<Utc>,
    pub streak: i64,
    pub uncertain: bool,
}

/// One answer from a source, stored as a whole or not at all.
pub struct Answer<'a> {
    /// Names the source and what it was asked for.
    pub job: &'a str,
    pub series: Vec<(Key, Vec<Value>)>,
    /// Something in it could not be read.
    pub partial: bool,
    pub covers: Option<(DateTime<Utc>, DateTime<Utc>)>,
    /// For the time it spans, the answer holds everything there is for its
    /// areas, measures and sources: a value or a whole type that it lacks has
    /// been withdrawn.
    pub complete: bool,
}
impl<'a> Answer<'a> {
    pub fn new(job: &'a str, series: Vec<(Key, Vec<Value>)>) -> Self {
        Self {
            job,
            series,
            partial: false,
            covers: None,
            complete: false,
        }
    }
}

#[derive(Clone)]
pub struct Store {
    /// SQLite has one writer at a time.
    writer: SqlitePool,
    readers: SqlitePool,
    /// Reads that could not be noted in the file, such as on a full disk. They
    /// count as failed, so that a source is not asked again at once.
    unsaved: Arc<Mutex<BTreeMap<String, DateTime<Utc>>>>,
    /// The file is only read, see [`Store::only_read`].
    only_read: bool,
    writes: Arc<Mutex<WriteHealth>>,
}

/// The latest actual database operation, not a sensor value or a provider's
/// promise of complete coverage. All timestamps here are since this process started.
#[derive(Clone, Copy, Default, Serialize)]
pub(crate) struct WriteHealth {
    pub last_committed_at: Option<DateTime<Utc>>,
    pub last_answer_saved_at: Option<DateTime<Utc>>,
    pub last_failed_at: Option<DateTime<Utc>>,
    pub failed: bool,
}

fn time(seconds: i64) -> Result<DateTime<Utc>, sqlx::Error> {
    DateTime::from_timestamp(seconds, 0)
        .ok_or_else(|| sqlx::Error::Decode("time out of range".into()))
}

fn pool(connections: u32) -> SqlitePoolOptions {
    SqlitePoolOptions::new()
        .max_connections(connections)
        // They are in this process and cannot be lost on the way.
        .test_before_acquire(false)
}

/// Ordered, one per start, and each ending no later than the next begins.
fn tidy(mut values: Vec<Value>) -> Vec<Value> {
    // Stable, so the last one given for a start is the one that stays.
    values.sort_by_key(|v| v.start);
    let mut tidy: Vec<Value> = Vec::with_capacity(values.len());
    for value in values {
        if tidy.last().is_some_and(|last| last.start == value.start) {
            tidy.pop();
        }
        if let Some(last) = tidy.last_mut() {
            last.end = last.end.min(value.start);
        }
        tidy.push(value);
    }
    tidy
}

impl Store {
    pub(crate) fn reader_pool(&self) -> &SqlitePool {
        &self.readers
    }
    /// Opens the file, creating it or bringing its tables up to date.
    pub async fn open(path: &Path) -> Result<Self, OpenError> {
        if let Some(dir) = path.parent().filter(|dir| !dir.as_os_str().is_empty()) {
            std::fs::create_dir_all(dir)?;
        }
        let mut file = std::fs::OpenOptions::new();
        file.write(true).create(true).truncate(false);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut file, 0o600);
        file.open(path)?;
        // The journal mode is left alone until the file is known to be ours.
        let plain = SqliteConnectOptions::new()
            .filename(path)
            .foreign_keys(false);
        let mut connection = SqliteConnection::connect_with(&plain).await?;
        let prepared = async {
            prepare(&mut connection, path, MIGRATIONS).await?;
            verify_current_schema(&mut connection).await?;
            Ok::<_, OpenError>(())
        }
        .await;
        connection.close().await?;
        prepared?;
        eprintln!("Database schema version {}.", MIGRATIONS.len());

        let options = plain
            .foreign_keys(true)
            .journal_mode(SqliteJournalMode::Wal)
            .synchronous(SqliteSynchronous::Normal);
        Ok(Self {
            writer: pool(1).connect_with(options.clone()).await?,
            readers: pool(4)
                .connect_with(options.pragma("query_only", "ON"))
                .await?,
            unsaved: Arc::default(),
            only_read: false,
            writes: Arc::default(),
        })
    }

    /// Open an existing database without creating it, changing journal mode,
    /// running migrations, or obtaining a writable SQLite connection. SQLite
    /// still takes normal locks and may need WAL/SHM sidecars.
    pub async fn open_read_only(path: &Path) -> Result<Self, OpenError> {
        let metadata = std::fs::metadata(path)?;
        if !metadata.is_file() || metadata.len() == 0 {
            return Err(OpenError::Foreign);
        }
        let options = SqliteConnectOptions::new()
            .filename(path)
            .read_only(true)
            .create_if_missing(false)
            .foreign_keys(true)
            .pragma("query_only", "ON");
        let readers = pool(4).connect_with(options).await?;
        let mut connection = readers.acquire().await?;
        verify_offline_schema(&mut connection).await?;
        drop(connection);
        Ok(Self {
            writer: readers.clone(),
            readers,
            unsaved: Arc::default(),
            only_read: true,
            writes: Arc::default(),
        })
    }

    /// The same tables, gone when the process ends.
    pub async fn in_memory() -> Result<Self, OpenError> {
        // Every connection has a memory of its own, so there is only ever one.
        let only = pool(1)
            .idle_timeout(None)
            .max_lifetime(None)
            .connect_with(SqliteConnectOptions::new().in_memory(true))
            .await?;
        {
            let mut connection = only.acquire().await?;
            prepare(&mut connection, Path::new(""), MIGRATIONS).await?;
            verify_current_schema(&mut connection).await?;
        }
        Ok(Self {
            writer: only.clone(),
            readers: only,
            unsaved: Arc::default(),
            only_read: false,
            writes: Arc::default(),
        })
    }

    /// A small, bounded check of the actual reader connection. Do not write a
    /// probe record or scan the retained history, even on a large database.
    pub(crate) async fn readable(&self, deadline: std::time::Duration) -> bool {
        tokio::time::timeout(deadline, async {
            let mut connection = self.readers.acquire().await?;
            verify_current_schema(&mut connection).await
        })
        .await
        .is_ok_and(|result| result.is_ok())
    }

    pub(crate) fn write_health(&self) -> WriteHealth {
        *self.writes.lock().expect("never held across a panic")
    }

    pub(crate) fn unpersisted_jobs(&self) -> usize {
        if self.only_read {
            return 0;
        }
        self.unsaved
            .lock()
            .expect("never held across a panic")
            .len()
    }

    fn record_write(&self, succeeded: bool, answer: bool) {
        let mut writes = self.writes.lock().expect("never held across a panic");
        let now = Utc::now();
        writes.failed = !succeeded;
        if succeeded {
            writes.last_committed_at = Some(now);
            if answer {
                writes.last_answer_saved_at = Some(now);
            }
        } else {
            writes.last_failed_at = Some(now);
        }
    }

    pub(crate) async fn close(self) {
        self.writer.close().await;
        self.readers.close().await;
    }

    pub(crate) fn is_read_only(&self) -> bool {
        self.only_read
    }

    /// Leaves the file as it is: every read counts as failed, in this process only.
    pub fn only_read(self) -> Self {
        Self {
            only_read: true,
            ..self
        }
    }

    /// Retain the newest actual frequency sample in each UTC minute. This
    /// is a separate instantaneous quantity, not a delivery interval. Never
    /// create history from the fetch time or alter a read-only database.
    pub(crate) async fn save_frequency(
        &self,
        area: &str,
        source: &str,
        job: &str,
        samples: &[Value],
        now: DateTime<Utc>,
    ) -> Result<(), sqlx::Error> {
        if self.only_read {
            return Ok(());
        }
        let result = self
            .try_save_frequency(area, source, job, samples, now)
            .await;
        if result.is_err() {
            self.record_write(false, true);
        }
        result
    }

    async fn try_save_frequency(
        &self,
        area: &str,
        source: &str,
        job: &str,
        samples: &[Value],
        now: DateTime<Utc>,
    ) -> Result<(), sqlx::Error> {
        let mut minutes = BTreeMap::new();
        for sample in samples.iter().filter(|v| {
            v.start <= now
                && v.value.is_finite()
                && v.value > 0.0
                && v.value < 1000.0
                && !v.estimated
                && v.end > v.start
                && v.end - v.start <= Duration::minutes(1)
        }) {
            let Some(measured) = sample.start.timestamp_nanos_opt() else {
                continue;
            };
            let minute = sample.start.timestamp().div_euclid(60) * 60;
            let existing = minutes.entry(minute).or_insert((measured, sample.value));
            if measured >= existing.0 {
                *existing = (measured, sample.value);
            }
        }
        let mut tx = self.writer.begin().await?;
        for (minute, (measured, hz)) in minutes {
            sqlx::query("INSERT INTO frequency_samples(area,source,minute_s,measured_ns,hz) VALUES(?,?,?,?,?)
                ON CONFLICT(area,source,minute_s) DO UPDATE SET measured_ns=excluded.measured_ns,hz=excluded.hz
                WHERE excluded.measured_ns>frequency_samples.measured_ns OR
                (excluded.measured_ns=frequency_samples.measured_ns AND excluded.hz<>frequency_samples.hz)")
                .bind(area).bind(source).bind(minute).bind(measured).bind(hz).execute(&mut *tx).await?;
        }
        // Commit the attempt along with the actual measurements. Coverage is
        // deliberately NULL: a returned window may contain missing minutes.
        sqlx::query("INSERT INTO fetches(job,attempted_s,succeeded_s,failed) VALUES(?1,?2,?2,0)
            ON CONFLICT(job) DO UPDATE SET attempted_s=excluded.attempted_s,succeeded_s=excluded.succeeded_s,
            failed=0,covered_from_s=NULL,covered_to_s=NULL")
            .bind(job).bind(now.timestamp()).execute(&mut *tx).await?;
        tx.commit().await?;
        self.noted(job, now, Ok(()), true);
        Ok(())
    }

    /// The newest stored measurement at or before the instant, never more
    /// than one minute old. Use the minute key to read at most two buckets.
    pub(crate) async fn frequency_at(
        &self,
        area: &str,
        source: &str,
        at: DateTime<Utc>,
    ) -> Result<Option<(DateTime<Utc>, f64)>, sqlx::Error> {
        let Some(cutoff) = at.timestamp_nanos_opt() else {
            return Ok(None);
        };
        let Some(from) = cutoff.checked_sub(60_000_000_000) else {
            return Ok(None);
        };
        let start = (at.timestamp() - 60).div_euclid(60) * 60;
        let end = at.timestamp().div_euclid(60) * 60;
        let row = sqlx::query_as::<_, (i64, f64)>(
            "SELECT measured_ns,hz FROM frequency_samples
            WHERE area=? AND source=? AND minute_s BETWEEN ? AND ? AND measured_ns BETWEEN ? AND ?
            ORDER BY measured_ns DESC LIMIT 1",
        )
        .bind(area)
        .bind(source)
        .bind(start)
        .bind(end)
        .bind(from)
        .bind(cutoff)
        .fetch_optional(&self.readers)
        .await?;
        Ok(row.map(|(at, hz)| (DateTime::from_timestamp_nanos(at), hz)))
    }

    /// Stores an answer read at `now`. Values that it repeats are not written
    /// again; one that has changed replaces every stored value it overlaps.
    pub async fn save(&self, answer: Answer<'_>, now: DateTime<Utc>) {
        self.save_mode(answer, now, false).await;
    }

    /// Backfill never replaces an existing interval with a different value or
    /// resolution, even if a foreground writer commits just before it does.
    /// The successful/partial read marker and gap inserts share one transaction.
    pub(crate) async fn fill_gaps(&self, mut answer: Answer<'_>, now: DateTime<Utc>) {
        answer.complete = false;
        self.save_mode(answer, now, true).await;
    }

    async fn save_mode(&self, answer: Answer<'_>, now: DateTime<Utc>, fill_only: bool) {
        let job = answer.job;
        if self.only_read {
            return self.remember_failed(job, now);
        }
        self.noted(job, now, self.try_save(&answer, now, fill_only).await, true);
    }

    /// Read only the fixed direct-source cooldown, independent of fetch markers.
    pub(crate) async fn source_cooldown(&self) -> Result<Option<CooldownRecord>, sqlx::Error> {
        let row = sqlx::query!(
            r#"SELECT not_before_s,streak,uncertain AS "uncertain: bool"
             FROM source_cooldowns WHERE host='api.energidataservice.dk'"#
        )
        .fetch_optional(&self.readers)
        .await?;
        row.map(|row| {
            Ok(CooldownRecord {
                not_before: time(row.not_before_s)?,
                streak: row.streak,
                uncertain: row.uncertain,
            })
        })
        .transpose()
    }

    /// Save a real operational deadline (or clear it on transport recovery).
    /// No source fetch marker or observation is created by this write.
    pub(crate) async fn set_source_cooldown(&self, state: Option<CooldownRecord>) -> bool {
        if self.only_read {
            return false;
        }
        let now = Utc::now();
        let result = if let Some(state) = state {
            sqlx::query!(
                "INSERT INTO source_cooldowns(host,not_before_s,streak,uncertain)
                 VALUES('api.energidataservice.dk',?1,?2,?3)
                 ON CONFLICT(host) DO UPDATE SET not_before_s=excluded.not_before_s,
                 streak=excluded.streak,uncertain=excluded.uncertain",
                state.not_before.timestamp(),
                state.streak,
                state.uncertain,
            )
            .execute(&self.writer)
            .await
        } else {
            sqlx::query!("DELETE FROM source_cooldowns WHERE host='api.energidataservice.dk'")
                .execute(&self.writer)
                .await
        };
        let ok = result.is_ok();
        self.noted("source-cooldown/energinet", now, result.map(|_| ()), false);
        ok
    }

    /// Notes that a source did not answer. What it gave earlier stays.
    pub async fn save_failure(&self, job: &str, now: DateTime<Utc>) {
        if self.only_read {
            return self.remember_failed(job, now);
        }
        let result = sqlx::query!(
            "INSERT INTO fetches(job,attempted_s,failed) VALUES(?,?,1)
             ON CONFLICT(job) DO UPDATE SET attempted_s=excluded.attempted_s, failed=1",
            job,
            now.timestamp(),
        )
        .execute(&self.writer)
        .await;
        self.noted(job, now, result.map(|_| ()), false);
    }

    fn remember_failed(&self, job: &str, now: DateTime<Utc>) {
        let mut unsaved = self.unsaved.lock().expect("never held across a panic");
        unsaved.insert(job.to_owned(), now);
    }

    fn noted(&self, job: &str, now: DateTime<Utc>, result: Result<(), sqlx::Error>, answer: bool) {
        self.record_write(result.is_ok(), answer);
        match result {
            Ok(()) => {
                let mut unsaved = self.unsaved.lock().expect("never held across a panic");
                unsaved.remove(job);
            }
            Err(error) => {
                eprintln!("Cannot write to the database: {error}");
                self.remember_failed(job, now);
            }
        }
    }

    async fn try_save(
        &self,
        answer: &Answer<'_>,
        now: DateTime<Utc>,
        fill_only: bool,
    ) -> Result<(), sqlx::Error> {
        let mut tx = self.writer.begin_with("BEGIN IMMEDIATE").await?;
        let mut series = Vec::with_capacity(answer.series.len());
        for (key, values) in &answer.series {
            let id = series_id(&mut tx, key).await?;
            series.push((id, tidy(values.clone())));
        }
        let all = || series.iter().flat_map(|(_, values)| values);
        let span = all().map(|v| v.start).min().zip(all().map(|v| v.end).max());
        let span = span.filter(|_| answer.complete);
        if span.is_some() {
            // A type that is gone altogether is withdrawn too.
            for (key, _) in &answer.series {
                for id in siblings(&mut tx, key).await? {
                    if series.iter().all(|(known, _)| *known != id) {
                        series.push((id, Vec::new()));
                    }
                }
            }
        }
        // The coverage claimed by a historical response must survive gap-only
        // insertion: a broad incoming interval might be rejected due to a
        // smaller overlapping interval already stored.
        let mut proved = answer.covers;
        let mut partial = answer.partial;
        let mut verify = if fill_only && proved.is_some() {
            Some(series.iter().map(|(id, _)| *id).collect::<Vec<_>>())
        } else {
            None
        };
        for (id, mut new) in series {
            if fill_only
                && let Some((from, to)) = new.first().zip(new.last()).map(|(a, b)| (a.start, b.end))
            {
                let old = values(&mut tx, id, from, to).await?;
                // An exact native reread may certify the retained interval
                // without altering the original value or written timestamp.
                for v in &new {
                    if old
                        .binary_search_by_key(&v.start, |p| p.start)
                        .ok()
                        .is_some_and(|i| old[i].legacy_unverified && same_interval(&old[i], v))
                    {
                        verify_interval(&mut tx, id, v.start).await?;
                    }
                }
                new.retain(|v| {
                    let before = old.partition_point(|p| p.start < v.end);
                    before == 0 || old[before - 1].end <= v.start
                });
            }
            write(&mut tx, id, new, span, now).await?;
        }
        if let Some((from, to)) = proved
            && let Some(ids) = verify.take()
        {
            let mut covered = !ids.is_empty();
            for id in ids {
                let mut until = from;
                for value in values(&mut tx, id, from, to).await? {
                    if value.legacy_unverified {
                        continue;
                    }
                    if value.start > until {
                        break;
                    }
                    until = until.max(value.end);
                }
                covered &= until >= to;
            }
            if !covered {
                proved = None;
                partial = true;
            }
        }
        let before = fetched(&mut tx, answer.job).await?;
        let earlier = before.and_then(|b| b.covered);
        let covered = match (earlier, proved) {
            // A historical verification failure invalidates this chunk's
            // coverage marker, rather than inheriting a stale claim.
            (_, None) if fill_only && answer.covers.is_some() => None,
            // Only a range that meets the earlier one extends it.
            (Some((from, to)), Some((start, end))) if start <= to && from <= end => {
                Some((from.min(start), to.max(end)))
            }
            (earlier, new) => new.or(earlier),
        };
        sqlx::query!(
            "INSERT INTO fetches(job,attempted_s,succeeded_s,failed,covered_from_s,covered_to_s)
             VALUES(?1,?2,?2,?3,?4,?5) ON CONFLICT(job) DO UPDATE SET
             attempted_s=excluded.attempted_s, succeeded_s=excluded.succeeded_s, failed=excluded.failed,
             covered_from_s=excluded.covered_from_s, covered_to_s=excluded.covered_to_s",
            answer.job,
            now.timestamp(),
            partial,
            covered.map(|c| c.0.timestamp()),
            covered.map(|c| c.1.timestamp()),
        )
        .execute(&mut *tx)
        .await?;
        tx.commit().await
    }

    pub async fn fetched(&self, job: &str) -> Result<Option<Fetched>, sqlx::Error> {
        let stored = fetched(&mut *self.readers.acquire().await?, job).await?;
        let unsaved = self.unsaved.lock().expect("never held across a panic");
        Ok(match unsaved.get(job) {
            Some(&attempted) => Some(Fetched {
                attempted,
                failed: true,
                succeeded: stored.and_then(|f| f.succeeded),
                covered: stored.and_then(|f| f.covered),
            }),
            None => stored,
        })
    }

    /// Persisted historical chunk attempts are the resume cursor. Read them
    /// together instead of visiting thousands of finished jobs on restart.
    pub(crate) async fn backfill_states(&self) -> Result<BTreeMap<String, Fetched>, sqlx::Error> {
        let mut states = self.persisted_backfill_states().await?;
        let unsaved = self.unsaved.lock().expect("never held across a panic");
        for (job, attempted) in unsaved
            .iter()
            .filter(|(job, _)| job.starts_with("backfill/"))
        {
            let previous = states.get(job);
            states.insert(
                job.clone(),
                Fetched {
                    attempted: *attempted,
                    failed: true,
                    succeeded: previous.and_then(|s| s.succeeded),
                    covered: previous.and_then(|s| s.covered),
                },
            );
        }
        Ok(states)
    }

    /// Durable markers only. Operational reporting must not present an
    /// unsaved, in-memory write failure as persisted collection progress.
    pub(crate) async fn persisted_backfill_states(
        &self,
    ) -> Result<BTreeMap<String, Fetched>, sqlx::Error> {
        let rows = sqlx::query_as!(
            BackfillMarker,
            r#"SELECT job,attempted_s,succeeded_s,failed AS "failed: bool",covered_from_s,covered_to_s
             FROM fetches WHERE job GLOB 'backfill/*'"#,
        )
        .fetch_all(&self.readers)
        .await?;
        backfill_markers(rows)
    }

    /// The audit reads only exact canonical job keys in the current plan,
    /// not arbitrarily old attempt history. SQLite's primary key indexes
    /// the JSON set in one query, without a parameter for each chunk.
    pub(crate) async fn persisted_backfill_states_for(
        &self,
        jobs: &[String],
    ) -> Result<BTreeMap<String, Fetched>, sqlx::Error> {
        let ids = serde_json::json!(jobs).to_string();
        let rows = sqlx::query_as!(
            BackfillMarker,
            r#"SELECT job,attempted_s,succeeded_s,failed AS "failed: bool",covered_from_s,covered_to_s
             FROM fetches WHERE job IN (SELECT value FROM json_each(?1))"#,
            ids
        )
        .fetch_all(&self.readers)
        .await?;
        backfill_markers(rows)
    }

    /// Every series of the measure in the area, with the values that touch the
    /// time from `from` until `to`, oldest first.
    pub async fn read(
        &self,
        measure: Measure,
        area: &Area,
        from: DateTime<Utc>,
        to: DateTime<Utc>,
    ) -> Result<Vec<Series>, sqlx::Error> {
        self.read_intervals(measure, area, from, to, false).await
    }

    /// Include legacy observations for reporting their unverified spans, never
    /// directly in a measured answer.
    pub(crate) async fn read_raw(
        &self,
        measure: Measure,
        area: &Area,
        from: DateTime<Utc>,
        to: DateTime<Utc>,
    ) -> Result<Vec<Series>, sqlx::Error> {
        self.read_intervals(measure, area, from, to, true).await
    }

    async fn read_intervals(
        &self,
        measure: Measure,
        area: &Area,
        from: DateTime<Utc>,
        to: DateTime<Utc>,
        raw: bool,
    ) -> Result<Vec<Series>, sqlx::Error> {
        let mut connection = self.readers.acquire().await?;
        let mut found = Vec::new();
        for (id, series) in named(&mut connection, measure, area).await? {
            let mut values = values(&mut connection, id, from, to).await?;
            if !raw {
                values.retain(|v| !v.legacy_unverified);
            }
            if !values.is_empty() {
                found.push(Series { values, ..series });
            }
        }
        Ok(found)
    }

    /// Several measures from one coherent SQLite snapshot. The range queries
    /// still use the per-series primary-key index, with no table-wide scan.
    pub(crate) async fn read_many(
        &self,
        keys: &[(Measure, Area)],
        from: DateTime<Utc>,
        to: DateTime<Utc>,
    ) -> Result<BTreeMap<(Measure, Area), Vec<Series>>, sqlx::Error> {
        self.read_many_intervals(keys, from, to, false).await
    }

    /// Historical balances need the known type roster even if an old type's
    /// readings are wholly unverified. Keep flags on these internal values.
    pub(crate) async fn read_many_raw(
        &self,
        keys: &[(Measure, Area)],
        from: DateTime<Utc>,
        to: DateTime<Utc>,
    ) -> Result<BTreeMap<(Measure, Area), Vec<Series>>, sqlx::Error> {
        self.read_many_intervals(keys, from, to, true).await
    }

    async fn read_many_intervals(
        &self,
        keys: &[(Measure, Area)],
        from: DateTime<Utc>,
        to: DateTime<Utc>,
        raw: bool,
    ) -> Result<BTreeMap<(Measure, Area), Vec<Series>>, sqlx::Error> {
        let mut tx = self.readers.begin().await?;
        let mut all = BTreeMap::new();
        for (measure, area) in keys {
            let mut found = Vec::new();
            for (id, series) in named(&mut tx, *measure, area).await? {
                let mut values = values(&mut tx, id, from, to).await?;
                if !raw {
                    values.retain(|v| !v.legacy_unverified);
                }
                if !values.is_empty() {
                    found.push(Series { values, ..series });
                }
            }
            all.insert((*measure, area.clone()), found);
        }
        tx.commit().await?;
        Ok(all)
    }
}

/// The series of the measure in the area, still without values.
async fn named(
    connection: &mut SqliteConnection,
    measure: Measure,
    area: &Area,
) -> Result<Vec<(i64, Series)>, sqlx::Error> {
    let (kind, name, to_area) = area.columns();
    let rows = sqlx::query!(
        "SELECT id,variant,source,unit FROM series
         WHERE measure=? AND area_kind=? AND area=? AND to_area=? ORDER BY variant,source,unit",
        measure.name(),
        kind,
        name,
        to_area,
    )
    .fetch_all(connection)
    .await?;
    Ok(rows
        .into_iter()
        .map(|row| {
            let values = Vec::new();
            let series = Series {
                variant: row.variant,
                source: row.source,
                unit: row.unit,
                values,
            };
            (row.id, series)
        })
        .collect())
}

/// Every type that the source has of the key's measure in its area.
async fn siblings(connection: &mut SqliteConnection, key: &Key) -> Result<Vec<i64>, sqlx::Error> {
    let all = named(connection, key.measure, &key.area).await?;
    let own = all.into_iter().filter(|(_, s)| s.source == key.source);
    Ok(own.map(|(id, _)| id).collect())
}

#[cfg(test)]
impl Store {
    /// As if every read had been made this much earlier.
    pub async fn age(&self, by: Duration) {
        sqlx::query(
            "UPDATE fetches SET attempted_s=attempted_s-?1, succeeded_s=succeeded_s-?1,
             covered_from_s=covered_from_s-?1, covered_to_s=covered_to_s-?1",
        )
        .bind(by.num_seconds())
        .execute(&self.writer)
        .await
        .unwrap();
    }
}

/// Validate required tables/columns, migration records and schema objects.
/// Reading one row per table exercises real storage without scanning history.
/// This is deliberately not a replacement for a full integrity/backup check.
async fn verify_current_schema(connection: &mut SqliteConnection) -> Result<(), sqlx::Error> {
    let id: i64 = sqlx::query_scalar("PRAGMA application_id")
        .fetch_one(&mut *connection)
        .await?;
    let version: i64 = sqlx::query_scalar("PRAGMA user_version")
        .fetch_one(&mut *connection)
        .await?;
    let invalid = || sqlx::Error::Protocol("database schema is incomplete or inconsistent".into());
    if id != APPLICATION_ID || version != MIGRATIONS.len() as i64 {
        return Err(invalid());
    }
    // The small migration ledger must have every version exactly once.
    let versions: Vec<i64> =
        sqlx::query_scalar("SELECT version FROM schema_migrations ORDER BY version LIMIT ?")
            .bind(version + 1)
            .fetch_all(&mut *connection)
            .await?;
    if !versions.iter().copied().eq(1..=version) {
        return Err(invalid());
    }
    let objects: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM sqlite_schema WHERE
        (type='trigger' AND name='observations_do_not_overlap' AND tbl_name='observations') OR
        (type='index' AND name IN ('observations_reported_extrema','observations_explorer_value','observations_explorer_written','observations_explorer_status') AND tbl_name='observations')",
    )
    .fetch_one(&mut *connection)
    .await?;
    if objects != 5 {
        return Err(invalid());
    }
    // Explicit column lists must be in sync with the current migration schema.
    for query in [
        "SELECT id,measure,area_kind,area,to_area,variant,source,unit FROM series LIMIT 1",
        "SELECT series_id,start_s,end_s,value,estimated,written_s,grid_interval_unverified FROM observations LIMIT 1",
        "SELECT job,attempted_s,succeeded_s,failed,covered_from_s,covered_to_s FROM fetches LIMIT 1",
        "SELECT area,source,minute_s,measured_ns,hz FROM frequency_samples LIMIT 1",
        "SELECT version,applied_s,app_version FROM schema_migrations LIMIT 1",
        "SELECT host,not_before_s,streak,uncertain FROM source_cooldowns LIMIT 1",
    ] {
        sqlx::query(query).fetch_optional(&mut *connection).await?;
    }
    Ok(())
}

/// Check the file identity and version before using its tables. No migration
/// or schema/journal setting is allowed on the inspection path.
async fn verify_offline_schema(connection: &mut SqliteConnection) -> Result<(), OpenError> {
    let id: i64 = sqlx::query_scalar("PRAGMA application_id")
        .fetch_one(&mut *connection)
        .await
        .map_err(|error| match error {
            sqlx::Error::Database(e) if e.code().as_deref() == Some("26") => OpenError::Foreign,
            error => error.into(),
        })?;
    if id != APPLICATION_ID {
        return Err(OpenError::Foreign);
    }
    let version: i64 = sqlx::query_scalar("PRAGMA user_version")
        .fetch_one(&mut *connection)
        .await?;
    let newest = MIGRATIONS.len() as i64;
    if version <= 0 {
        return Err(OpenError::InvalidVersion(version));
    }
    if version < newest {
        return Err(OpenError::Older(version));
    }
    if version > newest {
        return Err(OpenError::Newer(version));
    }
    verify_current_schema(connection).await?;
    Ok(())
}

async fn prepare(
    connection: &mut SqliteConnection,
    path: &Path,
    migrations: &[&'static str],
) -> Result<(), OpenError> {
    let newest = migrations.len() as i64;
    let not_ours = |error: sqlx::Error| match error {
        // SQLITE_NOTADB
        sqlx::Error::Database(e) if e.code().as_deref() == Some("26") => OpenError::Foreign,
        error => error.into(),
    };
    let id: i64 = sqlx::query_scalar("PRAGMA application_id")
        .fetch_one(&mut *connection)
        .await
        .map_err(not_ours)?;
    let version: i64 = sqlx::query_scalar("PRAGMA user_version")
        .fetch_one(&mut *connection)
        .await?;
    let objects: i64 = sqlx::query_scalar("SELECT count(*) FROM sqlite_schema")
        .fetch_one(&mut *connection)
        .await
        .map_err(not_ours)?;
    let empty = id == 0 && version == 0 && objects == 0;
    if !empty && id != APPLICATION_ID {
        return Err(OpenError::Foreign);
    }
    // SQLite's user_version is signed. A negative version is not a valid
    // migration index and must be rejected before backing up or modifying it.
    if version < 0 {
        return Err(OpenError::InvalidVersion(version));
    }
    if version > newest {
        return Err(OpenError::Newer(version));
    }
    if version == newest {
        return Ok(());
    }
    if !empty {
        back_up(connection, path, version).await?;
    }
    // Foreign keys are off on this connection, so that a migration can rebuild
    // a table that others refer to. They are checked before it is kept.
    let mut tx = connection.begin_with("BEGIN IMMEDIATE").await?;
    let migrated = async {
        for sql in &migrations[version as usize..] {
            sqlx::raw_sql(*sql).execute(&mut *tx).await?;
        }
        if newest >= LISTED_FROM {
            for applied in version + 1..=newest {
                sqlx::query(
                    "INSERT INTO schema_migrations(version,applied_s,app_version) VALUES(?,?,?)
                     ON CONFLICT(version) DO UPDATE SET
                     applied_s=excluded.applied_s, app_version=excluded.app_version",
                )
                .bind(applied)
                .bind(Utc::now().timestamp())
                .bind(env!("CARGO_PKG_VERSION"))
                .execute(&mut *tx)
                .await?;
            }
        }
        if sqlx::query("PRAGMA foreign_key_check")
            .fetch_optional(&mut *tx)
            .await?
            .is_some()
        {
            return Err(sqlx::Error::Protocol("a migration broke a reference".into()).into());
        }
        // Constants only; a pragma takes no bound values.
        sqlx::raw_sql(AssertSqlSafe(format!(
            "PRAGMA application_id={APPLICATION_ID}; PRAGMA user_version={newest};"
        )))
        .execute(&mut *tx)
        .await?;
        // A malformed older file may contain an object that none of the
        // new migration statements touches. Check the actual target schema
        // before committing the version change. Older/synthetic migration
        // lists are used by tests to create and break historical fixtures.
        if migrations == MIGRATIONS {
            verify_current_schema(&mut tx).await?;
        }
        Ok::<(), OpenError>(())
    }
    .await;
    match migrated {
        Ok(()) => tx.commit().await?,
        Err(error) => {
            // Do not defer rollback to Drop: the caller must never close or
            // reopen the file as a newer version after a failed migration.
            tx.rollback().await?;
            return Err(error);
        }
    }
    Ok(())
}

/// A copy from before an upgrade, beside the file. Much of the history cannot
/// be read from its source again.
async fn back_up(
    connection: &mut SqliteConnection,
    path: &Path,
    version: i64,
) -> Result<(), OpenError> {
    let mut name = path.as_os_str().to_owned();
    name.push(format!(".v{version}.bak"));
    let done = PathBuf::from(name);
    let parent = path
        .parent()
        .filter(|dir| !dir.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    // A private, uniquely created file: never truncate an old .tmp or follow
    // a symlink left by another attempt. The old named backup remains intact
    // until the new snapshot has been fully written and synced.
    let unfinished = tempfile::Builder::new()
        .prefix(".control-room-backup-")
        .tempfile_in(parent)?;
    let target = unfinished
        .path()
        .to_str()
        .ok_or_else(|| std::io::Error::other("the path is not valid Unicode"))?;
    sqlx::query("VACUUM INTO ?")
        .bind(target)
        .execute(connection)
        .await?;
    // A corrupted or incomplete snapshot must not be used as permission to
    // change the original. VACUUM INTO does not fsync its destination itself.
    let mut snapshot = SqliteConnection::connect_with(
        &SqliteConnectOptions::new()
            .filename(unfinished.path())
            .read_only(true),
    )
    .await?;
    let snapshot_id: i64 = sqlx::query_scalar("PRAGMA application_id")
        .fetch_one(&mut snapshot)
        .await?;
    let snapshot_version: i64 = sqlx::query_scalar("PRAGMA user_version")
        .fetch_one(&mut snapshot)
        .await?;
    let check: String = sqlx::query_scalar("PRAGMA quick_check")
        .fetch_one(&mut snapshot)
        .await?;
    snapshot.close().await?;
    if snapshot_id != APPLICATION_ID || snapshot_version != version || check != "ok" {
        return Err(
            sqlx::Error::Protocol("pre-migration backup verification failed".into()).into(),
        );
    }
    unfinished.as_file().sync_all()?;
    unfinished.persist(&done).map_err(|error| error.error)?;
    // Make the completed backup's directory entry durable before altering
    // the source. Directory sync is available on Unix filesystems.
    #[cfg(unix)]
    std::fs::File::open(parent)?.sync_all()?;
    eprintln!("Saved a copy of the database before upgrading it.");
    Ok(())
}

async fn series_id(connection: &mut SqliteConnection, key: &Key) -> Result<i64, sqlx::Error> {
    let (kind, area, to) = key.area.columns();
    if let Some(id) = sqlx::query_scalar!(
        "SELECT id FROM series WHERE measure=? AND area_kind=? AND area=? AND to_area=?
        AND variant=? AND source=? AND unit=?",
        key.measure.name(),
        kind,
        area,
        to,
        key.variant,
        key.source,
        key.unit,
    )
    .fetch_optional(&mut *connection)
    .await?
    {
        return Ok(id);
    }
    sqlx::query_scalar!(
        "INSERT INTO series(measure,area_kind,area,to_area,variant,source,unit)
        VALUES(?,?,?,?,?,?,?) RETURNING id",
        key.measure.name(),
        kind,
        area,
        to,
        key.variant,
        key.source,
        key.unit,
    )
    .fetch_one(connection)
    .await
}

/// They never overlap, so of those that begin before the range only the nearest
/// can reach into it.
const VALUES: &str = "SELECT start_s,end_s,value,estimated,grid_interval_unverified FROM observations WHERE series_id=?1
     AND start_s>=coalesce((SELECT max(start_s) FROM observations
                            WHERE series_id=?1 AND start_s<=?2),?2)
     AND start_s<?3 AND end_s>?2 ORDER BY start_s";

/// The stored values that touch the range.
async fn values(
    connection: &mut SqliteConnection,
    series: i64,
    from: DateTime<Utc>,
    to: DateTime<Utc>,
) -> Result<Vec<Value>, sqlx::Error> {
    sqlx::query_as::<_, (i64, i64, f64, bool, bool)>(VALUES)
        .bind(series)
        .bind(from.timestamp())
        .bind(to.timestamp())
        .fetch_all(connection)
        .await?
        .into_iter()
        .map(|(start, end, value, estimated, legacy_unverified)| {
            Ok(Value {
                start: time(start)?,
                end: time(end)?,
                value,
                estimated,
                legacy_unverified,
            })
        })
        .collect()
}

fn same_interval(old: &Value, new: &Value) -> bool {
    !new.legacy_unverified
        && old.start == new.start
        && old.end == new.end
        && old.value == new.value
        && old.estimated == new.estimated
}

/// The numeric observation and its original write time are deliberately unchanged.
async fn verify_interval(
    connection: &mut SqliteConnection,
    series: i64,
    start: DateTime<Utc>,
) -> Result<(), sqlx::Error> {
    sqlx::query("UPDATE observations SET grid_interval_unverified=0 WHERE series_id=? AND start_s=? AND grid_interval_unverified=1")
        .bind(series).bind(start.timestamp()).execute(connection).await?;
    Ok(())
}

/// `new` is tidy. Stored values within `complete` that it lacks are removed.
async fn write(
    connection: &mut SqliteConnection,
    series: i64,
    new: Vec<Value>,
    complete: Option<(DateTime<Utc>, DateTime<Utc>)>,
    now: DateTime<Utc>,
) -> Result<(), sqlx::Error> {
    let own = new.first().zip(new.last()).map(|(a, b)| (a.start, b.end));
    let Some((from, to)) = complete.or(own) else {
        return Ok(());
    };
    let mut new: BTreeMap<DateTime<Utc>, Value> = new.into_iter().map(|v| (v.start, v)).collect();
    for old in values(connection, series, from, to).await? {
        // The same value, or a shorter one with nothing after it: an answer
        // that ends early may not tell how long its last interval is.
        let repeated = new.get(&old.start).is_some_and(|v| {
            (v.value, v.estimated) == (old.value, old.estimated)
                && v.end <= old.end
                && new
                    .range(v.end..)
                    .next()
                    .is_none_or(|(&next, _)| next >= old.end)
        });
        if repeated {
            if old.legacy_unverified && new.get(&old.start).is_some_and(|v| same_interval(&old, v))
            {
                verify_interval(connection, series, old.start).await?;
            }
            new.remove(&old.start);
            continue;
        }
        let replaced = new
            .range(..old.end)
            .next_back()
            .is_some_and(|(_, v)| v.end > old.start);
        if replaced || complete.is_some_and(|(from, to)| from <= old.start && old.end <= to) {
            sqlx::query!(
                "DELETE FROM observations WHERE series_id=? AND start_s=?",
                series,
                old.start.timestamp(),
            )
            .execute(&mut *connection)
            .await?;
        }
    }
    for value in new.into_values() {
        if value.legacy_unverified {
            return Err(sqlx::Error::Protocol(
                "legacy observation is not an authoritative new read".into(),
            ));
        }
        sqlx::query!(
            "INSERT INTO observations(series_id,start_s,end_s,value,estimated,written_s)
             VALUES(?,?,?,?,?,?)",
            series,
            value.start.timestamp(),
            value.end.timestamp(),
            value.value,
            value.estimated,
            now.timestamp(),
        )
        .execute(&mut *connection)
        .await?;
    }
    Ok(())
}

async fn fetched(
    connection: &mut SqliteConnection,
    job: &str,
) -> Result<Option<Fetched>, sqlx::Error> {
    let row = sqlx::query!(
        r#"SELECT attempted_s,succeeded_s,failed AS "failed: bool",covered_from_s,covered_to_s FROM fetches WHERE job=?"#,
        job,
    )
    .fetch_optional(connection)
    .await?;
    row.map(|row| {
        Ok(Fetched {
            attempted: time(row.attempted_s)?,
            succeeded: row.succeeded_s.map(time).transpose()?,
            failed: row.failed,
            covered: row
                .covered_from_s
                .zip(row.covered_to_s)
                .map(|(a, b)| Ok::<_, sqlx::Error>((time(a)?, time(b)?)))
                .transpose()?,
        })
    })
    .transpose()
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Duration;

    fn at(minutes: i64) -> DateTime<Utc> {
        DateTime::from_timestamp(1_800_000_000, 0).unwrap() + Duration::minutes(minutes)
    }
    fn value(start: i64, end: i64, value: f64) -> Value {
        Value::new(at(start), at(end), value)
    }
    #[tokio::test]
    async fn frequency_overlapping_windows_keep_one_actual_sample_per_area_minute() {
        let (_dir, store) = fresh().await;
        let start = at(0);
        let latest = start + Duration::seconds(58);
        let job = "frequency/NSA/rebase-svk";
        let sample = |when, hz| Value::new(when, when + Duration::seconds(1), hz);
        let values = [sample(start, 49.9), sample(latest, 50.03)];
        store
            .save_frequency("NSA", "rebase-svk", job, &values, at(1))
            .await
            .unwrap();
        for _ in 0..10 {
            store
                .save_frequency("NSA", "rebase-svk", job, &values[..1], at(2))
                .await
                .unwrap();
        }
        store
            .save_frequency(
                "CESA",
                "rebase-mavir",
                "frequency/CESA/rebase-mavir",
                &values,
                at(2),
            )
            .await
            .unwrap();
        let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM frequency_samples")
            .fetch_one(&store.readers)
            .await
            .unwrap();
        assert_eq!(count, 2);
        assert_eq!(
            store
                .frequency_at("NSA", "rebase-svk", at(1))
                .await
                .unwrap(),
            Some((latest, 50.03))
        );
        assert!(
            store
                .frequency_at("NSA", "rebase-svk", at(2))
                .await
                .unwrap()
                .is_none()
        );
        let read = store.fetched(job).await.unwrap().unwrap();
        assert_eq!(read.succeeded, Some(at(2)));
        assert!(!read.failed && read.covered.is_none());
    }

    fn key(source: &'static str, variant: &str) -> Key {
        Key {
            measure: Measure::Generation,
            area: Area::Zone("SE3".into()),
            variant: variant.into(),
            source,
            unit: "MW",
        }
    }
    fn answer(series: Vec<(Key, Vec<Value>)>) -> Answer<'static> {
        Answer::new("test", series)
    }
    async fn all(store: &Store) -> Vec<(String, String, Vec<Value>)> {
        store
            .read(
                Measure::Generation,
                &Area::Zone("SE3".into()),
                at(-100_000),
                at(100_000),
            )
            .await
            .unwrap()
            .into_iter()
            .map(|s| (s.source, s.variant, s.values))
            .collect()
    }
    async fn fresh() -> (tempfile::TempDir, Store) {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&dir.path().join("new/db.sqlite"))
            .await
            .unwrap();
        (dir, store)
    }

    #[tokio::test]
    async fn new_values_replace_what_they_overlap_and_sources_stay_apart() {
        let (_dir, store) = fresh().await;
        let hours = vec![
            value(0, 60, 1.0),
            value(60, 120, 2.0),
            value(120, 180, -3.0),
        ];
        let first = answer(vec![(key("svk", ""), hours.clone())]);
        store.save(first, at(0)).await;
        // The middle hour comes again as quarters, one of them missing.
        let quarters = vec![value(60, 75, 4.0), value(75, 90, 0.0), value(105, 120, 5.0)];
        let second = answer(vec![
            (key("svk", ""), quarters.clone()),
            (key("esett", ""), vec![value(0, 60, 9.0)]),
        ]);
        store.save(second, at(1)).await;
        let mut expected = vec![hours[0]];
        expected.extend(quarters);
        expected.push(hours[2]);
        assert_eq!(
            all(&store).await,
            [
                ("esett".into(), String::new(), vec![value(0, 60, 9.0)]),
                ("svk".into(), String::new(), expected)
            ]
        );
        // Only what touches the range, also what began before it.
        let area = Area::Zone("SE3".into());
        let read = store.read(Measure::Generation, &area, at(130), at(140));
        assert_eq!(read.await.unwrap()[0].values, [hours[2]]);
        // A half-open interval does not hold its end.
        let read = store.read(Measure::Generation, &area, at(180), at(200));
        assert!(read.await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn repeated_values_are_not_written_again() {
        let (_dir, store) = fresh().await;
        let values = || vec![value(0, 60, 1.0), value(60, 120, 2.0)];
        store
            .save(answer(vec![(key("svk", ""), values())]), at(0))
            .await;
        let mut revised = values();
        revised[1].value = 2.5;
        store
            .save(answer(vec![(key("svk", ""), revised)]), at(9))
            .await;
        let written: Vec<i64> =
            sqlx::query_scalar("SELECT written_s FROM observations ORDER BY start_s")
                .fetch_all(&store.readers)
                .await
                .unwrap();
        assert_eq!(written, [at(0).timestamp(), at(9).timestamp()]);
    }

    #[tokio::test]
    async fn overlaps_within_an_answer_are_cut_and_the_table_refuses_the_rest() {
        let (_dir, store) = fresh().await;
        let messy = vec![
            value(45, 105, 2.0),
            value(0, 60, 1.0),
            value(200, 260, 7.0),
            value(200, 215, 8.0),
        ];
        store
            .save(answer(vec![(key("svk", ""), messy)]), at(0))
            .await;
        assert_eq!(
            all(&store).await[0].2,
            [value(0, 45, 1.0), value(45, 105, 2.0), value(200, 215, 8.0)]
        );
        for (start, end) in [(10, 20), (-10, 10), (100, 110), (-10, 300)] {
            let row = sqlx::query("INSERT INTO observations(series_id,start_s,end_s,value,estimated,written_s) VALUES(1,?,?,0,0,0)")
                .bind(at(start).timestamp())
                .bind(at(end).timestamp());
            assert!(row.execute(&store.writer).await.is_err(), "{start}");
        }
        let row = sqlx::query("INSERT INTO observations(series_id,start_s,end_s,value,estimated,written_s) VALUES(1,?,?,0,0,0)")
            .bind(at(105).timestamp())
            .bind(at(200).timestamp());
        row.execute(&store.writer).await.unwrap();
    }

    #[tokio::test]
    async fn a_complete_answer_withdraws_what_it_lacks() {
        let (_dir, store) = fresh().await;
        let complete = |series| Answer {
            complete: true,
            ..answer(series)
        };
        let hydro = |v| (key("esett", "hydro"), vec![value(0, 60, v)]);
        let rest = (
            key("esett", "unspecified"),
            vec![value(0, 60, 20.0), value(60, 120, 1.0)],
        );
        let other = (key("svk", "hydro"), vec![value(0, 60, 5.0)]);
        store.save(answer(vec![other]), at(0)).await;
        store.save(complete(vec![hydro(80.0), rest]), at(0)).await;
        store.save(complete(vec![hydro(100.0)]), at(1)).await;
        assert_eq!(
            all(&store).await,
            [
                ("esett".into(), "hydro".into(), vec![value(0, 60, 100.0)]),
                ("svk".into(), "hydro".into(), vec![value(0, 60, 5.0)]),
                // The answer said nothing of the hour after.
                (
                    "esett".into(),
                    "unspecified".into(),
                    vec![value(60, 120, 1.0)]
                ),
            ]
        );
    }

    #[tokio::test]
    async fn a_guessed_length_does_not_shorten_an_interval() {
        let store = Store::in_memory().await.unwrap();
        let save = async |values| {
            let series = vec![(key("svk", ""), values)];
            store.save(answer(series), at(0)).await;
            all(&store).await[0].2.clone()
        };
        let hour = vec![value(0, 60, 1.0)];
        assert_eq!(save(hour.clone()).await, hour);
        assert_eq!(save(vec![value(0, 15, 1.0)]).await, hour);
        // Quarters after it, or another value, say that it was one.
        let quarters = vec![value(0, 15, 1.0), value(15, 30, 1.0)];
        assert_eq!(save(quarters.clone()).await, quarters);
        assert_eq!(save(hour.clone()).await, hour);
        let other = vec![value(0, 15, 2.0)];
        assert_eq!(save(other.clone()).await, other);
    }

    #[tokio::test]
    async fn a_read_that_cannot_be_written_counts_as_failed() {
        let (_dir, store) = fresh().await;
        store.save(answer(Vec::new()), at(0)).await;
        sqlx::query("PRAGMA query_only=ON")
            .execute(&store.writer)
            .await
            .unwrap();
        store.save(answer(Vec::new()), at(10)).await;
        let read = store.fetched("test").await.unwrap();
        assert_eq!(Fetched::status(read), Status::Stale);
        assert_eq!(read.unwrap().succeeded, Some(at(0)));
        let due = |minutes| {
            let (ttl, retry) = (Duration::minutes(30), Duration::minutes(5));
            Fetched::due(read, at(minutes), ttl, retry)
        };
        assert!(!due(14) && due(15) && due(9));
    }

    #[tokio::test]
    async fn a_read_is_remembered_with_the_unbroken_range_it_covers() {
        let (_dir, store) = fresh().await;
        let covers = |from, to| Answer {
            covers: Some((at(from), at(to))),
            ..answer(Vec::new())
        };
        assert_eq!(store.fetched("test").await.unwrap(), None);
        store.save_failure("test", at(0)).await;
        let failed = store.fetched("test").await.unwrap().unwrap();
        assert_eq!((failed.succeeded, failed.failed), (None, true));

        for (range, expected) in [
            ((0, 100), (0, 100)),
            ((90, 150), (0, 150)),
            // A gap: only the newer range counts.
            ((200, 250), (200, 250)),
        ] {
            store.save(covers(range.0, range.1), at(300)).await;
            let now = store.fetched("test").await.unwrap().unwrap();
            assert_eq!(now.covered, Some((at(expected.0), at(expected.1))));
            assert_eq!((now.succeeded, now.failed), (Some(at(300)), false));
        }
        // The clock may have been set back.
        store.save_failure("test", at(-50)).await;
        let failed = store.fetched("test").await.unwrap().unwrap();
        assert_eq!((failed.succeeded, failed.failed), (Some(at(300)), true));
    }

    #[tokio::test]
    async fn checked_fetch_state_columns_preserve_nulls_and_failure_flags() {
        let (_dir, store) = fresh().await;
        store.save_failure("backfill/failed", at(0)).await;
        store
            .save(
                Answer {
                    covers: Some((at(0), at(60))),
                    ..Answer::new(
                        "backfill/covered",
                        vec![(key("svk", ""), vec![value(0, 60, 0.0)])],
                    )
                },
                at(1),
            )
            .await;
        store
            .save(Answer::new("backfill/empty", Vec::new()), at(2))
            .await;
        store.save_failure("other", at(3)).await;
        let states = store.backfill_states().await.unwrap();
        assert_eq!(states.len(), 3);
        assert_eq!(
            states["backfill/failed"],
            Fetched {
                attempted: at(0),
                succeeded: None,
                failed: true,
                covered: None
            }
        );
        assert_eq!(
            states["backfill/covered"],
            Fetched {
                attempted: at(1),
                succeeded: Some(at(1)),
                failed: false,
                covered: Some((at(0), at(60)))
            }
        );
        assert_eq!(
            states["backfill/empty"],
            Fetched {
                attempted: at(2),
                succeeded: Some(at(2)),
                failed: false,
                covered: None
            }
        );
        for (job, state) in states {
            assert_eq!(store.fetched(&job).await.unwrap(), Some(state));
        }
    }

    #[test]
    fn scratch_schema_uses_every_registered_migration_in_order() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/migrations");
        let mut files: Vec<_> = std::fs::read_dir(dir)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .filter(|path| path.extension().is_some_and(|ext| ext == "sql"))
            .collect();
        files.sort();
        let sql: Vec<_> = files
            .iter()
            .map(|path| std::fs::read_to_string(path).unwrap())
            .collect();
        assert_eq!(sql, MIGRATIONS, "keep all numbered SQL files registered");
    }

    /// A range must be found by its key, not by going through the whole series.
    #[tokio::test]
    async fn ranges_are_read_by_key() {
        let store = Store::in_memory().await.unwrap();
        let plan: Vec<(i64, i64, i64, String)> =
            sqlx::query_as(AssertSqlSafe(format!("EXPLAIN QUERY PLAN {VALUES}")))
                .bind(1)
                .bind(2)
                .bind(3)
                .fetch_all(&store.readers)
                .await
                .unwrap();
        let steps = plan.iter().map(|row| row.3.as_str());
        let tables: Vec<&str> = steps.filter(|s| s.contains("observations")).collect();
        assert_eq!(tables.len(), 2, "{tables:?}");
        let by_key = "USING PRIMARY KEY (series_id=? AND start_s";
        assert!(tables.iter().all(|s| s.contains(by_key)), "{tables:?}");
    }

    #[tokio::test]
    async fn legacy_grid_migration_preserves_rows_and_only_exact_rereads_confirm() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("db.sqlite");
        let options = SqliteConnectOptions::new()
            .filename(&path)
            .create_if_missing(true);
        let mut connection = SqliteConnection::connect_with(&options).await.unwrap();
        prepare(&mut connection, &path, &MIGRATIONS[..4])
            .await
            .unwrap();
        sqlx::raw_sql(
            "INSERT INTO series VALUES(1,'generation','zone','SE3','','','rebase-entsoe','MW'),
                                      (2,'generation','zone','SE3','','','svk','MW');
             INSERT INTO observations(series_id,start_s,end_s,value,estimated,written_s) VALUES
               (1,1800000000,1800000900,0,0,123),
               (1,1800000900,1800007200,-5,1,124),
               (1,1800007200,1800010800,7,0,125),
               (2,1800000000,1800003600,9,0,126);",
        )
        .execute(&mut connection)
        .await
        .unwrap();
        connection.close().await.unwrap();
        let store = Store::open(&path).await.unwrap();
        let raw_rows =
            || {
                sqlx::query_as::<_, (i64,i64,i64,f64,bool,i64,bool)>(
            "SELECT series_id,start_s,end_s,value,estimated,written_s,grid_interval_unverified
             FROM observations ORDER BY series_id,start_s").fetch_all(&store.readers)
            };
        assert_eq!(
            raw_rows().await.unwrap(),
            [
                (1, 1800000000, 1800000900, 0.0, false, 123, true),
                (1, 1800000900, 1800007200, -5.0, true, 124, true),
                (1, 1800007200, 1800010800, 7.0, false, 125, true),
                (2, 1800000000, 1800003600, 9.0, false, 126, false),
            ]
        );
        assert_eq!(
            all(&store).await,
            [("svk".into(), "".into(), vec![value(0, 60, 9.0)])]
        );
        let raw = store
            .read_raw(
                Measure::Generation,
                &Area::Zone("SE3".into()),
                at(0),
                at(180),
            )
            .await
            .unwrap();
        assert_eq!(
            raw.iter()
                .find(|series| series.source == "rebase-entsoe")
                .unwrap()
                .values
                .len(),
            3
        );

        let mut shorter = value(15, 30, -5.0);
        shorter.estimated = true;
        store
            .fill_gaps(
                answer(vec![(
                    key("rebase-entsoe", ""),
                    vec![value(0, 15, 0.0), shorter, value(120, 180, 8.0)],
                )]),
                at(200),
            )
            .await;
        let rows = raw_rows().await.unwrap();
        assert_eq!(rows[0], (1, 1800000000, 1800000900, 0.0, false, 123, false));
        assert_eq!(rows[1], (1, 1800000900, 1800007200, -5.0, true, 124, true));
        assert_eq!(rows[2], (1, 1800007200, 1800010800, 7.0, false, 125, true));
        store
            .save(
                answer(vec![(key("rebase-entsoe", ""), vec![value(120, 180, 8.0)])]),
                at(201),
            )
            .await;
        let rows = raw_rows().await.unwrap();
        assert_eq!(
            rows[2],
            (
                1,
                1800007200,
                1800010800,
                8.0,
                false,
                at(201).timestamp(),
                false
            )
        );
    }

    #[tokio::test]
    async fn an_older_file_is_copied_and_upgraded_with_its_values() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("db.sqlite");
        let options = SqliteConnectOptions::new()
            .filename(&path)
            .create_if_missing(true);
        let mut connection = SqliteConnection::connect_with(&options).await.unwrap();
        // As the first release made it, with a value.
        prepare(&mut connection, &path, &MIGRATIONS[..1])
            .await
            .unwrap();
        sqlx::raw_sql(
            "INSERT INTO series VALUES(1,'generation','zone','SE3','','','svk','MW');
             INSERT INTO observations(series_id,start_s,end_s,value,estimated,written_s) VALUES(1,1799996400,1800000000,5,0,0);",
        )
        .execute(&mut connection)
        .await
        .unwrap();
        connection.close().await.unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let private = std::fs::Permissions::from_mode(0o600);
            std::fs::set_permissions(&path, private).unwrap();
        }
        let store = Store::open(&path).await.unwrap();
        assert_eq!(all(&store).await[0].2, [value(-60, 0, 5.0)]);
        let hour = vec![value(0, 60, 1.0)];
        store
            .save(answer(vec![(key("svk", ""), hour)]), at(0))
            .await;
        // What was applied before the list existed has no time.
        let listed = "SELECT version, applied_s IS NOT NULL, app_version FROM schema_migrations";
        let rows: Vec<(i64, bool, Option<String>)> = sqlx::query_as(listed)
            .fetch_all(&store.readers)
            .await
            .unwrap();
        let own = Some(env!("CARGO_PKG_VERSION").to_owned());
        assert_eq!(
            rows,
            [
                (1, false, None),
                (2, true, own.clone()),
                (3, true, own.clone()),
                (4, true, own.clone()),
                (5, true, own.clone()),
                (6, true, own.clone()),
                (7, true, own.clone())
            ]
        );
        store.writer.close().await;
        store.readers.close().await;

        let mut connection = SqliteConnection::connect_with(&options).await.unwrap();
        let with = |last| {
            [
                MIGRATIONS[0],
                MIGRATIONS[1],
                MIGRATIONS[2],
                MIGRATIONS[3],
                MIGRATIONS[4],
                MIGRATIONS[5],
                MIGRATIONS[6],
                last,
            ]
        };
        let broken = with("ALTER TABLE series ADD COLUMN x TEXT; nonsense;");
        assert!(prepare(&mut connection, &path, &broken).await.is_err());
        // A failed migration must leave no partial column or version change.
        connection.close().await.unwrap();
        let mut connection = SqliteConnection::connect_with(&options).await.unwrap();
        let version: i64 = sqlx::query_scalar("PRAGMA user_version")
            .fetch_one(&mut connection)
            .await
            .unwrap();
        assert_eq!(version, MIGRATIONS.len() as i64);
        let integrity: String = sqlx::query_scalar("PRAGMA integrity_check")
            .fetch_one(&mut connection)
            .await
            .unwrap();
        assert_eq!(integrity, "ok");
        let partial_column: i64 =
            sqlx::query_scalar("SELECT count(*) FROM pragma_table_info('series') WHERE name='x'")
                .fetch_one(&mut connection)
                .await
                .unwrap();
        assert_eq!(partial_column, 0);
        let good = with("ALTER TABLE series ADD COLUMN x TEXT;");
        prepare(&mut connection, &path, &good).await.unwrap();
        // Prepared again: nothing left to do.
        prepare(&mut connection, &path, &good).await.unwrap();
        let count: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM observations JOIN series ON id=series_id WHERE x IS NULL",
        )
        .fetch_one(&mut connection)
        .await
        .unwrap();
        assert_eq!(count, 2);
        let rows: Vec<(i64, bool, Option<String>)> = sqlx::query_as(listed)
            .fetch_all(&mut connection)
            .await
            .unwrap();
        assert_eq!(
            rows[1..],
            [
                (2, true, own.clone()),
                (3, true, own.clone()),
                (4, true, own.clone()),
                (5, true, own.clone()),
                (6, true, own.clone()),
                (7, true, own.clone()),
                (8, true, own)
            ]
        );
        connection.close().await.unwrap();

        // The file is now too new for this version.
        assert!(matches!(Store::open(&path).await, Err(OpenError::Newer(8))));
        let copy = dir.path().join("db.sqlite.v7.bak");
        assert!(dir.path().join("db.sqlite.v1.bak").exists());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            for file in [&path, &copy] {
                let mode = std::fs::metadata(file).unwrap().permissions().mode();
                assert_eq!(mode & 0o777, 0o600);
            }
        }
        assert_eq!(all(&Store::open(&copy).await.unwrap()).await.len(), 1);
    }

    #[tokio::test]
    async fn persisted_backfill_progress_excludes_unsaved_failure_overlay() {
        let (_dir, store) = fresh().await;
        let job = "backfill/test-progress";
        store.save(Answer::new(job, Vec::new()), at(0)).await;
        sqlx::query("PRAGMA query_only=ON")
            .execute(&store.writer)
            .await
            .unwrap();
        store.save_failure(job, at(1)).await;
        let durable = store.persisted_backfill_states().await.unwrap();
        let filtered = store
            .persisted_backfill_states_for(&[job.into()])
            .await
            .unwrap();
        assert_eq!(filtered, durable);
        assert!(
            store
                .persisted_backfill_states_for(&["backfill/other".into()])
                .await
                .unwrap()
                .is_empty()
        );
        let plan: Vec<(i64, i64, i64, String)> = sqlx::query_as(
            "EXPLAIN QUERY PLAN SELECT job FROM fetches WHERE job IN (SELECT value FROM json_each(?1))"
        ).bind(r#"["backfill/test-progress"]"#).fetch_all(store.reader_pool()).await.unwrap();
        assert!(
            plan.iter()
                .any(|row| row.3.contains("SEARCH fetches USING PRIMARY KEY")
                    || row.3.contains("SEARCH fetches USING COVERING INDEX")),
            "{plan:?}"
        );
        let scheduler = store.backfill_states().await.unwrap();
        assert_eq!(durable[job].attempted, at(0));
        assert!(!durable[job].failed);
        assert_eq!(scheduler[job].attempted, at(1));
        assert!(scheduler[job].failed);
    }

    #[tokio::test]
    async fn write_health_reports_failure_and_recovery_without_a_probe_write() {
        let (_dir, store) = fresh().await;
        assert!(store.write_health().last_committed_at.is_none());
        assert!(store.readable(std::time::Duration::from_secs(1)).await);
        // A simulated unavailable writer does not prevent cache reads.
        sqlx::query("PRAGMA query_only=ON")
            .execute(&store.writer)
            .await
            .unwrap();
        store.save_failure("synthetic/write", at(0)).await;
        let report = store.write_health();
        assert!(report.failed);
        assert!(report.last_failed_at.is_some());
        assert_eq!(store.unpersisted_jobs(), 1);
        assert!(store.readable(std::time::Duration::from_secs(1)).await);
        sqlx::query("PRAGMA query_only=OFF")
            .execute(&store.writer)
            .await
            .unwrap();
        store.save_failure("synthetic/write", at(1)).await;
        let report = store.write_health();
        assert!(!report.failed);
        assert!(report.last_failed_at.is_some());
        assert!(report.last_committed_at.is_some());
        assert!(report.last_answer_saved_at.is_none());
        assert_eq!(store.unpersisted_jobs(), 0);
        // A source answer, including an empty reply, is a different timestamp
        // from the successful persistence of a failed source attempt.
        store
            .save(Answer::new("synthetic/write", Vec::new()), at(2))
            .await;
        assert!(store.write_health().last_answer_saved_at.is_some());
        // Simulate SQLITE_FULL in an isolated file, not actual host disk exhaustion.
        let pages: i64 = sqlx::query_scalar("PRAGMA page_count")
            .fetch_one(&store.writer)
            .await
            .unwrap();
        sqlx::query(AssertSqlSafe(format!("PRAGMA max_page_count={pages}")))
            .execute(&store.writer)
            .await
            .unwrap();
        store.save_failure(&"x".repeat(1_000_000), at(3)).await;
        assert!(store.write_health().failed);
        assert!(store.readable(std::time::Duration::from_secs(1)).await);
    }

    #[tokio::test]
    async fn version_six_preserves_legacy_rows_and_persists_only_retry_metadata() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("db.sqlite");
        let options = SqliteConnectOptions::new()
            .filename(&path)
            .create_if_missing(true);
        let mut connection = SqliteConnection::connect_with(&options).await.unwrap();
        prepare(&mut connection, &path, &MIGRATIONS[..5])
            .await
            .unwrap();
        sqlx::raw_sql("INSERT INTO series VALUES(1,'generation','zone','SE3','','','svk','MW'); INSERT INTO observations(series_id,start_s,end_s,value,estimated,written_s,grid_interval_unverified) VALUES(1,1800000000,1800000900,0,0,123,0);")
            .execute(&mut connection).await.unwrap();
        connection.close().await.unwrap();
        let store = Store::open(&path).await.unwrap();
        assert!(dir.path().join("db.sqlite.v5.bak").is_file());
        assert!(store.source_cooldown().await.unwrap().is_none());
        let rows: Vec<(i64, i64, f64, i64, bool)> = sqlx::query_as(
            "SELECT start_s,end_s,value,written_s,grid_interval_unverified FROM observations",
        )
        .fetch_all(&store.readers)
        .await
        .unwrap();
        assert_eq!(rows, vec![(1800000000, 1800000900, 0., 123, false)]);
        let state = CooldownRecord {
            not_before: DateTime::from_timestamp(1800010000, 0).unwrap(),
            streak: 2,
            uncertain: false,
        };
        assert!(store.set_source_cooldown(Some(state)).await);
        store.close().await;
        let offline = Store::open_read_only(&path).await.unwrap();
        assert_eq!(offline.source_cooldown().await.unwrap(), Some(state));
        assert!(!offline.set_source_cooldown(None).await);
        assert_eq!(offline.source_cooldown().await.unwrap(), Some(state));
        offline.close().await;
        let backup = SqliteConnectOptions::new()
            .filename(dir.path().join("db.sqlite.v5.bak"))
            .read_only(true);
        let mut previous = SqliteConnection::connect_with(&backup).await.unwrap();
        let version: i64 = sqlx::query_scalar("PRAGMA user_version")
            .fetch_one(&mut previous)
            .await
            .unwrap();
        assert_eq!(version, 5);
        let count: i64 =
            sqlx::query_scalar("SELECT COUNT(*) FROM observations WHERE value=0 AND written_s=123")
                .fetch_one(&mut previous)
                .await
                .unwrap();
        assert_eq!(count, 1);
    }

    #[tokio::test]
    async fn version_seven_indexes_preserve_the_schema_six_backup_and_cooldown() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("db.sqlite");
        let options = SqliteConnectOptions::new()
            .filename(&path)
            .create_if_missing(true);
        let mut connection = SqliteConnection::connect_with(&options).await.unwrap();
        prepare(&mut connection, &path, &MIGRATIONS[..6])
            .await
            .unwrap();
        sqlx::raw_sql("INSERT INTO series VALUES(1,'generation','zone','SE3','','','svk','MW'); INSERT INTO observations(series_id,start_s,end_s,value,estimated,written_s,grid_interval_unverified) VALUES(1,1800000000,1800000900,0,1,123,1); INSERT INTO source_cooldowns VALUES('api.energidataservice.dk',1800010000,2,0);").execute(&mut connection).await.unwrap();
        connection.close().await.unwrap();
        let old = std::fs::read(&path).unwrap();
        assert!(matches!(
            Store::open_read_only(&path).await,
            Err(OpenError::Older(6))
        ));
        assert_eq!(std::fs::read(&path).unwrap(), old);
        let store = Store::open(&path).await.unwrap();
        store.close().await;
        let backup = dir.path().join("db.sqlite.v6.bak");
        let sql = "SELECT series_id,start_s,end_s,value,estimated,written_s,grid_interval_unverified FROM observations";
        for (file, version) in [(&backup, 6), (&path, 7)] {
            let mut reader = SqliteConnection::connect_with(
                &SqliteConnectOptions::new().filename(file).read_only(true),
            )
            .await
            .unwrap();
            assert_eq!(
                sqlx::query_scalar::<_, i64>("PRAGMA user_version")
                    .fetch_one(&mut reader)
                    .await
                    .unwrap(),
                version
            );
            assert_eq!(
                sqlx::query_scalar::<_, String>("PRAGMA integrity_check")
                    .fetch_one(&mut reader)
                    .await
                    .unwrap(),
                "ok"
            );
            assert_eq!(
                sqlx::query_as::<_, (i64, i64, i64, f64, i64, i64, i64)>(sql)
                    .fetch_one(&mut reader)
                    .await
                    .unwrap(),
                (1, 1800000000, 1800000900, 0., 1, 123, 1)
            );
            assert_eq!(
                sqlx::query_as::<_, (String, i64, i64, i64)>("SELECT * FROM source_cooldowns")
                    .fetch_one(&mut reader)
                    .await
                    .unwrap(),
                ("api.energidataservice.dk".into(), 1800010000, 2, 0)
            );
            assert_eq!(sqlx::query_scalar::<_,i64>("SELECT count(*) FROM sqlite_schema WHERE type='index' AND name LIKE 'observations_explorer_%'").fetch_one(&mut reader).await.unwrap(),if version==7 {3} else {0});
        }
        let before = std::fs::read(&path).unwrap();
        Store::open_read_only(&path).await.unwrap().close().await;
        assert_eq!(std::fs::read(&path).unwrap(), before);
    }

    #[tokio::test]
    async fn a_new_file_lists_every_version() {
        let (_dir, store) = fresh().await;
        let rows: Vec<(i64, bool)> = sqlx::query_as(
            "SELECT version, applied_s>0 AND app_version<>'' FROM schema_migrations",
        )
        .fetch_all(&store.readers)
        .await
        .unwrap();
        assert_eq!(
            rows,
            [
                (1, true),
                (2, true),
                (3, true),
                (4, true),
                (5, true),
                (6, true),
                (7, true)
            ]
        );
        let version: i64 = sqlx::query_scalar("PRAGMA user_version")
            .fetch_one(&store.readers)
            .await
            .unwrap();
        assert_eq!(version, rows.len() as i64);
    }

    #[tokio::test]
    async fn negative_schema_versions_are_rejected_without_touching_the_file() {
        for version in [-1, i64::from(i32::MIN)] {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("db.sqlite");
            let options = SqliteConnectOptions::new()
                .filename(&path)
                .create_if_missing(true);
            let mut connection = SqliteConnection::connect_with(&options).await.unwrap();
            // A genuine older Control Room file, including its recorded value.
            prepare(&mut connection, &path, &MIGRATIONS[..1])
                .await
                .unwrap();
            sqlx::raw_sql(
                "INSERT INTO series VALUES(1,'generation','zone','SE3','','','svk','MW');
                INSERT INTO observations(series_id,start_s,end_s,value,estimated,written_s) VALUES(1,1799996400,1800000000,5,0,0);",
            )
            .execute(&mut connection)
            .await
            .unwrap();
            sqlx::raw_sql(AssertSqlSafe(format!("PRAGMA user_version={version}")))
                .execute(&mut connection)
                .await
                .unwrap();
            let stored: i64 = sqlx::query_scalar("PRAGMA user_version")
                .fetch_one(&mut connection)
                .await
                .unwrap();
            assert_eq!(stored, version);
            connection.close().await.unwrap();
            let before = std::fs::read(&path).unwrap();
            let filenames = || {
                let mut names: Vec<_> = std::fs::read_dir(dir.path())
                    .unwrap()
                    .map(|entry| entry.unwrap().file_name())
                    .collect();
                names.sort();
                names
            };
            let before_names = filenames();
            assert_eq!(before_names, [std::ffi::OsString::from("db.sqlite")]);
            let error = match Store::open(&path).await {
                Err(error) => error,
                Ok(_) => panic!("negative schema {version} was accepted"),
            };
            assert!(matches!(error, OpenError::InvalidVersion(actual) if actual == version));
            assert_eq!(
                error.to_string(),
                format!(
                    "the database has an invalid schema version ({version}); it was left as it is"
                )
            );
            assert_eq!(std::fs::read(&path).unwrap(), before);
            assert_eq!(
                filenames(),
                before_names,
                "no backup, journal or other file may be created"
            );
        }
    }

    #[tokio::test]
    async fn read_only_open_keeps_wal_values_and_cannot_write() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("db.sqlite");
        let live = Store::open(&path).await.unwrap();
        live.save(
            answer(vec![(key("svk", ""), vec![value(0, 60, 0.0)])]),
            at(0),
        )
        .await;
        // The writer is still open; a retained observation is present in WAL.
        let wal = dir.path().join("db.sqlite-wal");
        let before = std::fs::read(&path).unwrap();
        let wal_before = std::fs::read(&wal).unwrap();
        assert!(!wal_before.is_empty());
        let offline = Store::open_read_only(&path).await.unwrap();
        assert!(offline.is_read_only());
        assert_eq!(all(&offline).await[0].2, [value(0, 60, 0.0)]);
        let mode: String = sqlx::query_scalar("PRAGMA journal_mode")
            .fetch_one(&offline.readers)
            .await
            .unwrap();
        assert_eq!(mode, "wal");
        offline
            .save(
                answer(vec![(key("svk", ""), vec![value(0, 60, -8.0)])]),
                at(60),
            )
            .await;
        offline.save_failure("another-job", at(60)).await;
        offline
            .save_frequency(
                "NSA",
                "rebase-svk",
                "test/hz",
                &[Value::new(at(0), at(0) + Duration::seconds(1), 50.0)],
                at(60),
            )
            .await
            .unwrap();
        assert_eq!(all(&offline).await[0].2, [value(0, 60, 0.0)]);
        assert!(
            sqlx::query("DELETE FROM observations")
                .execute(&offline.writer)
                .await
                .is_err()
        );
        let count: i64 = sqlx::query_scalar("SELECT count(*) FROM frequency_samples")
            .fetch_one(&offline.readers)
            .await
            .unwrap();
        assert_eq!(count, 0);
        let count: i64 = sqlx::query_scalar("SELECT count(*) FROM fetches")
            .fetch_one(&offline.readers)
            .await
            .unwrap();
        assert_eq!(count, 1);
        offline.close().await;
        assert_eq!(std::fs::read(&path).unwrap(), before);
        assert_eq!(std::fs::read(&wal).unwrap(), wal_before);
        assert!(!dir.path().join("db.sqlite.v1.bak").exists());
        live.close().await;

        // A physically read-only file and no live writer are also accepted,
        // under normal WAL sidecar/lock requirements.
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o400)).unwrap();
        }
        let before = std::fs::read(&path).unwrap();
        let offline = Store::open_read_only(&path).await.unwrap();
        assert_eq!(all(&offline).await[0].2, [value(0, 60, 0.0)]);
        offline.close().await;
        assert_eq!(std::fs::read(&path).unwrap(), before);
    }

    #[tokio::test]
    async fn offline_refuses_missing_foreign_old_and_invalid_schema_without_mutating() {
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("missing/db.sqlite");
        assert!(matches!(
            Store::open_read_only(&missing).await,
            Err(OpenError::File(_))
        ));
        assert!(!missing.parent().unwrap().exists());
        let foreign = dir.path().join("foreign.sqlite");
        std::fs::write(&foreign, b"not a database").unwrap();
        let old = dir.path().join("old.sqlite");
        let options = SqliteConnectOptions::new()
            .filename(&old)
            .create_if_missing(true);
        let mut connection = SqliteConnection::connect_with(&options).await.unwrap();
        prepare(&mut connection, &old, &MIGRATIONS[..1])
            .await
            .unwrap();
        sqlx::raw_sql(
            "INSERT INTO series VALUES(1,'generation','zone','SE3','','','svk','MW');
             INSERT INTO observations VALUES(1,1799996400,1800000000,5,0,0);",
        )
        .execute(&mut connection)
        .await
        .unwrap();
        connection.close().await.unwrap();

        let invalid = dir.path().join("invalid.sqlite");
        let options = SqliteConnectOptions::new()
            .filename(&invalid)
            .create_if_missing(true);
        let mut connection = SqliteConnection::connect_with(&options).await.unwrap();
        sqlx::raw_sql(AssertSqlSafe(format!(
            "PRAGMA application_id={APPLICATION_ID}; PRAGMA user_version={}; CREATE TABLE unrelated(x)",
            MIGRATIONS.len()
        ))).execute(&mut connection).await.unwrap();
        connection.close().await.unwrap();
        let files = [&foreign, &old, &invalid];
        let before: Vec<_> = files
            .iter()
            .map(|file| std::fs::read(file).unwrap())
            .collect();
        assert!(matches!(
            Store::open_read_only(&foreign).await,
            Err(OpenError::Foreign)
        ));
        assert!(matches!(
            Store::open_read_only(&old).await,
            Err(OpenError::Older(1))
        ));
        assert!(matches!(
            Store::open_read_only(&invalid).await,
            Err(OpenError::Sql(_))
        ));
        let after: Vec<_> = files
            .iter()
            .map(|file| std::fs::read(file).unwrap())
            .collect();
        assert_eq!(before, after);
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), files.len());
    }

    #[tokio::test]
    async fn backup_destination_failure_leaves_old_database_and_previous_temp_untouched() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("db.sqlite");
        let options = SqliteConnectOptions::new()
            .filename(&path)
            .create_if_missing(true);
        let mut connection = SqliteConnection::connect_with(&options).await.unwrap();
        prepare(&mut connection, &path, &MIGRATIONS[..1])
            .await
            .unwrap();
        sqlx::raw_sql(
            "INSERT INTO series VALUES(1,'generation','zone','SE3','','','svk','MW');
             INSERT INTO observations VALUES(1,1799996400,1800000000,5,0,0);",
        )
        .execute(&mut connection)
        .await
        .unwrap();
        connection.close().await.unwrap();
        let before = std::fs::read(&path).unwrap();
        // An unavailable final backup path and a pre-existing, unrelated temp
        // file must not cause migration or truncation of any existing file.
        let unavailable = dir.path().join("db.sqlite.v1.bak");
        std::fs::create_dir(&unavailable).unwrap();
        let previous_temp = dir.path().join("db.sqlite.v1.tmp");
        std::fs::write(&previous_temp, b"previous unfinished copy").unwrap();
        assert!(matches!(Store::open(&path).await, Err(OpenError::File(_))));
        assert_eq!(std::fs::read(&path).unwrap(), before);
        assert_eq!(
            std::fs::read(&previous_temp).unwrap(),
            b"previous unfinished copy"
        );
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 3);
        let mut connection = SqliteConnection::connect_with(&options).await.unwrap();
        assert_eq!(
            sqlx::query_scalar::<_, i64>("PRAGMA user_version")
                .fetch_one(&mut connection)
                .await
                .unwrap(),
            1
        );
        assert_eq!(
            sqlx::query_scalar::<_, String>("PRAGMA integrity_check")
                .fetch_one(&mut connection)
                .await
                .unwrap(),
            "ok"
        );
        assert_eq!(
            sqlx::query_scalar::<_, f64>("SELECT value FROM observations")
                .fetch_one(&mut connection)
                .await
                .unwrap(),
            5.0
        );
    }

    #[tokio::test]
    async fn a_file_that_is_not_ours_is_left_alone() {
        let dir = tempfile::tempdir().unwrap();
        let text = dir.path().join("notes.txt");
        std::fs::write(
            &text,
            "not a database, but long enough to look at".repeat(9),
        )
        .unwrap();
        let other = dir.path().join("other.sqlite");
        let options = SqliteConnectOptions::new()
            .filename(&other)
            .create_if_missing(true);
        let mut connection = SqliteConnection::connect_with(&options).await.unwrap();
        sqlx::raw_sql("CREATE TABLE theirs(x)")
            .execute(&mut connection)
            .await
            .unwrap();
        connection.close().await.unwrap();
        for path in [text, other] {
            let before = std::fs::read(&path).unwrap();
            assert!(matches!(Store::open(&path).await, Err(OpenError::Foreign)));
            assert_eq!(std::fs::read(&path).unwrap(), before);
        }
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 2);
    }
}
