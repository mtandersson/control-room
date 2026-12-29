//! Single-process SQLite storage. The database is local, never directly exposed
//! as an HTTP/export interface. Provider data is denied unless reviewed exact
//! series rights cover its acquisition, retention and intended output.
//! Synthetic writes are private trusted generators only, never HTTP inputs.
use crate::domain::*;
use crate::rights::{Credit, Operation, Registry, RightsKey, Viewer, series_scope};
use chrono::{DateTime, Utc};
use sqlx::{
    Connection, Row, Sqlite, SqliteConnection, SqlitePool, Transaction,
    sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions},
};
use std::{path::Path, time::Duration};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum StoreError {
    #[error(transparent)]
    Domain(#[from] DomainError),
    #[error("local database error: {0}")]
    Sql(#[from] sqlx::Error),
    #[error("unsupported database schema version {0}")]
    Schema(i64),
    #[error("source identity conflicts with existing origin or checkpoint")]
    Source,
    #[error("source revision has conflicting content")]
    Revision,
    #[error("unsupported or corrupt stored values")]
    Corrupt,
    #[error("unavailable")]
    Unavailable,
}
type Result<T> = std::result::Result<T, StoreError>;
type Tx<'a> = Transaction<'a, Sqlite>;

/// One instance per process. Every writer uses the same one-connection pool.
#[derive(Clone)]
pub struct Store {
    writer: SqlitePool,
    readers: SqlitePool,
    registry: Registry<'static>,
}
/// Successful exclusive end of the fetched window. Separate streams can track
/// periodic polling and backfill without moving either cursor backwards.
#[derive(Clone)]
pub struct Checkpoint {
    pub provider: Id,
    pub origin: Origin,
    pub stream: Id,
    pub through: DateTime<Utc>,
}
#[derive(Debug)]
pub struct StoredObservation {
    pub local_revision: i64,
    pub observation: Observation,
    /// A reviewed provider attribution. None for independently generated demo data.
    /// Must accompany every provider observation shown or exported.
    pub credit: Option<Credit>,
}

struct SeriesFields<'a> {
    metric: &'static str,
    zone: Option<&'a ZoneId>,
    border: Option<&'a BorderId>,
    direction: Option<&'static str>,
    currency: Option<&'a str>,
}
impl SeriesKey {
    fn fields(&self) -> SeriesFields<'_> {
        let (metric, zone, border, direction, currency) = match &self.metric {
            Metric::ActualPhysicalFlow(b) => ("actual_physical_flow", None, Some(b), None, None),
            Metric::ScheduledExchange(b) => ("scheduled_exchange", None, Some(b), None, None),
            Metric::TransferCapacity { border, direction } => (
                "transfer_capacity",
                None,
                Some(border),
                Some(match direction {
                    Direction::AtoB => "a_to_b",
                    Direction::BtoA => "b_to_a",
                }),
                None,
            ),
            Metric::DayAheadPrice { zone, currency } => (
                "day_ahead_price",
                Some(zone),
                None,
                None,
                Some(currency.as_str()),
            ),
            Metric::DeliveredEnergy(z) => ("delivered_energy", Some(z), None, None, None),
        };
        SeriesFields {
            metric,
            zone,
            border,
            direction,
            currency,
        }
    }
    /// Unambiguous and stable; '|' is not legal in any identifier.
    fn db_id(&self) -> String {
        let f = self.fields();
        format!(
            "{}|{}|{}|{}|{}|{}|{}|{}|{}",
            self.provider.as_str(),
            self.upstream_series.as_str(),
            f.metric,
            f.zone.map_or("", ZoneId::as_str),
            f.border.map_or("", |b| b.a().as_str()),
            f.border.map_or("", |b| b.b().as_str()),
            f.direction.unwrap_or(""),
            f.currency.unwrap_or(""),
            self.resolution_seconds
        )
    }
}
fn synthetic_provider(provider: &Id) -> bool {
    provider
        .as_str()
        .strip_prefix("synthetic:")
        .is_some_and(|suffix| !suffix.is_empty())
}

/// Neither '!' nor '|' may occur in domain IDs. '!' separates complete,
/// already collision-free series keys, including metric, resolution, currency.
fn planned_stream(stream: &Id, planned: &[SeriesKey]) -> String {
    let mut keys: Vec<String> = planned.iter().map(SeriesKey::db_id).collect();
    keys.sort_unstable();
    keys.dedup();
    format!("{}!{}", stream.as_str(), keys.join("!"))
}

fn origin_str(o: Origin) -> &'static str {
    match o {
        Origin::Synthetic => "synthetic",
        Origin::Provider => "provider",
    }
}
fn quality_str(q: Quality) -> &'static str {
    match q {
        Quality::Reported => "reported",
        Quality::Missing => "missing",
        Quality::Estimated => "estimated",
        Quality::Corrected => "corrected",
        Quality::Preliminary => "preliminary",
    }
}
fn parse_quality(s: &str) -> Result<Quality> {
    match s {
        "reported" => Ok(Quality::Reported),
        "missing" => Ok(Quality::Missing),
        "estimated" => Ok(Quality::Estimated),
        "corrected" => Ok(Quality::Corrected),
        "preliminary" => Ok(Quality::Preliminary),
        _ => Err(StoreError::Corrupt),
    }
}
fn utc_s(t: i64) -> Result<DateTime<Utc>> {
    DateTime::from_timestamp(t, 0).ok_or(StoreError::Corrupt)
}
fn utc_us(t: i64) -> Result<DateTime<Utc>> {
    DateTime::from_timestamp_micros(t).ok_or(StoreError::Corrupt)
}
async fn source(tx: &mut Tx<'_>, id: &Id, origin: Origin) -> Result<()> {
    if synthetic_provider(id) != (origin == Origin::Synthetic) {
        return Err(StoreError::Unavailable);
    }
    sqlx::query("INSERT INTO sources(id,origin) VALUES(?,?) ON CONFLICT(id) DO NOTHING")
        .bind(id.as_str())
        .bind(origin_str(origin))
        .execute(&mut **tx)
        .await?;
    let actual: String = sqlx::query_scalar("SELECT origin FROM sources WHERE id=?")
        .bind(id.as_str())
        .fetch_one(&mut **tx)
        .await?;
    if actual != origin_str(origin) {
        return Err(StoreError::Source);
    }
    Ok(())
}
async fn zone(tx: &mut Tx<'_>, id: &ZoneId) -> Result<()> {
    sqlx::query("INSERT INTO zones(id) VALUES(?) ON CONFLICT DO NOTHING")
        .bind(id.as_str())
        .execute(&mut **tx)
        .await?;
    Ok(())
}
impl Store {
    /// Default-closed to all provider observations and provider metadata.
    pub async fn open(path: impl AsRef<Path>) -> Result<Self> {
        Self::open_with_registry(path, Registry::default()).await
    }

    /// Server-owned reviewed grants. No request parameter or config flag may
    /// be converted to a grant. Only anonymous/public rights are usable until
    /// genuine entitlement-checked authentication is implemented.
    pub async fn open_with_registry(
        path: impl AsRef<Path>,
        registry: Registry<'static>,
    ) -> Result<Self> {
        let options = SqliteConnectOptions::new()
            .filename(path.as_ref())
            .foreign_keys(true)
            .busy_timeout(Duration::from_secs(5));
        let rw = options
            .clone()
            .create_if_missing(true)
            .journal_mode(SqliteJournalMode::Wal);
        let mut connection = SqliteConnection::connect_with(&rw).await?;
        let mut migration = connection.begin().await?;
        let version: i64 = sqlx::query_scalar("PRAGMA user_version")
            .fetch_one(&mut *migration)
            .await?;
        match version {
            0 => {
                sqlx::raw_sql(include_str!("../migrations/0001_domain.sql"))
                    .execute(&mut *migration)
                    .await?;
                sqlx::query("PRAGMA user_version=1")
                    .execute(&mut *migration)
                    .await?;
            }
            1 => (),
            v => return Err(StoreError::Schema(v)),
        }
        migration.commit().await?;
        connection.close().await?;
        let writer = SqlitePoolOptions::new()
            .max_connections(1)
            .connect_with(rw)
            .await?;
        let readers = SqlitePoolOptions::new()
            .max_connections(4)
            .connect_with(options.read_only(true))
            .await?;
        Ok(Self {
            writer,
            readers,
            registry,
        })
    }

    /// Install a date-effective external alias; conflicting overlapping mappings
    /// are rejected. For inactive zones keep the old row rather than renaming it.
    pub async fn map_zone(
        &self,
        provider: &Id,
        origin: Origin,
        alias: &Id,
        zone_id: &ZoneId,
        valid: Interval,
    ) -> Result<()> {
        // Provider alias metadata has no exact series scope here. Keep closed
        // until real adapter mappings can be installed under a reviewed grant.
        if origin != Origin::Synthetic || !synthetic_provider(provider) {
            return Err(StoreError::Unavailable);
        }
        let mut tx = self.writer.begin().await?;
        source(&mut tx, provider, origin).await?;
        zone(&mut tx, zone_id).await?;
        sqlx::query("INSERT INTO zone_mappings(provider,alias,zone,valid_from,valid_until) SELECT ?,?,?,?,? WHERE NOT EXISTS(SELECT 1 FROM zone_mappings WHERE provider=? AND alias=? AND zone=? AND valid_from=? AND valid_until=?)")
            .bind(provider.as_str()).bind(alias.as_str()).bind(zone_id.as_str()).bind(valid.start().timestamp()).bind(valid.end().timestamp())
            .bind(provider.as_str()).bind(alias.as_str()).bind(zone_id.as_str()).bind(valid.start().timestamp()).bind(valid.end().timestamp())
            .execute(&mut *tx).await?;
        tx.commit().await?;
        Ok(())
    }
    pub async fn resolve_zone(
        &self,
        provider: &Id,
        alias: &Id,
        at: DateTime<Utc>,
    ) -> Result<Option<ZoneId>> {
        if !synthetic_provider(provider) {
            return Ok(None);
        }
        let id:Option<String>=sqlx::query_scalar("SELECT zone FROM zone_mappings WHERE provider=? AND alias=? AND valid_from<=? AND valid_until>? AND provider IN (SELECT id FROM sources WHERE origin='synthetic')")
            .bind(provider.as_str()).bind(alias.as_str()).bind(at.timestamp()).bind(at.timestamp()).fetch_optional(&self.readers).await?;
        Ok(id.map(ZoneId::new).transpose()?)
    }

    fn provider_credit(&self, key: &SeriesKey, operation: Operation) -> Option<Credit> {
        let scope = series_scope(key);
        self.registry
            .authorize(
                RightsKey {
                    provider: key.provider.as_str(),
                    series: key.upstream_series.as_str(),
                    scope: &scope,
                },
                &Viewer::anonymous(),
                operation,
                |credit| credit,
            )
            .ok()
    }

    fn provider_permitted(&self, key: &SeriesKey, operation: Operation) -> bool {
        self.provider_credit(key, operation).is_some()
    }

    /// Check every planned upstream series before a network request. This is
    /// also required for empty fetches. Ingestion and retention are separate.
    pub fn authorize_fetch(&self, provider: &Id, planned: &[SeriesKey]) -> Result<()> {
        if synthetic_provider(provider)
            || planned.is_empty()
            || planned.iter().any(|key| {
                &key.provider != provider
                    || !self.provider_permitted(key, Operation::Ingest)
                    || !self.provider_permitted(key, Operation::Retain)
            })
        {
            return Err(StoreError::Unavailable);
        }
        Ok(())
    }

    /// Internal deterministic generators only. Provider adapters cannot use
    /// this path; the explicit planned-series gate is required for real data.
    pub async fn ingest(
        &self,
        checkpoint: &Checkpoint,
        observations: &[Observation],
    ) -> Result<usize> {
        if checkpoint.origin != Origin::Synthetic || !synthetic_provider(&checkpoint.provider) {
            return Err(StoreError::Unavailable);
        }
        self.ingest_batch(checkpoint, observations, None).await
    }

    /// Re-check current rights after a fetch and before committing. Denying a
    /// single series aborts the entire batch, including successful checkpoint.
    pub async fn ingest_provider(
        &self,
        checkpoint: &Checkpoint,
        planned: &[SeriesKey],
        observations: &[Observation],
    ) -> Result<usize> {
        if checkpoint.origin != Origin::Provider {
            return Err(StoreError::Unavailable);
        }
        self.authorize_fetch(&checkpoint.provider, planned)?;
        if observations.iter().any(|o| {
            o.series.provider != checkpoint.provider
                || o.provenance.origin != Origin::Provider
                || !planned.contains(&o.series)
        }) {
            return Err(StoreError::Unavailable);
        }
        self.ingest_batch(checkpoint, observations, Some(planned))
            .await
    }

    /// All samples and the monotonic checkpoint are committed together.
    async fn ingest_batch(
        &self,
        checkpoint: &Checkpoint,
        observations: &[Observation],
        planned: Option<&[SeriesKey]>,
    ) -> Result<usize> {
        if checkpoint.through.timestamp_subsec_nanos() != 0 {
            return Err(DomainError::Interval.into());
        }
        let mut tx = self.writer.begin().await?;
        source(&mut tx, &checkpoint.provider, checkpoint.origin).await?;
        let mut inserted = 0;
        for o in observations {
            o.validate()?;
            if o.series.provider != checkpoint.provider || o.provenance.origin != checkpoint.origin
            {
                return Err(StoreError::Source);
            }
            inserted += usize::from(insert(&mut tx, o).await?);
        }
        let stream = match planned {
            Some(keys) => planned_stream(&checkpoint.stream, keys),
            None => checkpoint.stream.as_str().to_owned(),
        };
        sqlx::query("INSERT INTO ingest_state(provider,stream,through_s) VALUES(?,?,?) ON CONFLICT(provider,stream) DO UPDATE SET through_s=MAX(through_s,excluded.through_s)")
            .bind(checkpoint.provider.as_str()).bind(stream).bind(checkpoint.through.timestamp()).execute(&mut *tx).await?;
        if let Some(keys) = planned {
            self.authorize_fetch(&checkpoint.provider, keys)?;
        }
        tx.commit().await?;
        Ok(inserted)
    }
    pub async fn checkpoint(&self, provider: &Id, stream: &Id) -> Result<Option<DateTime<Utc>>> {
        if !synthetic_provider(provider) {
            return Ok(None);
        }
        sqlx::query_scalar("SELECT through_s FROM ingest_state WHERE provider=? AND stream=? AND provider IN (SELECT id FROM sources WHERE origin='synthetic')")
            .bind(provider.as_str())
            .bind(stream.as_str())
            .fetch_optional(&self.readers)
            .await?
            .map(utc_s)
            .transpose()
    }
    /// Internal scheduler cursor only; requires rights for all planned keys.
    /// No cursor belongs in public metadata. Re-check after the DB read too.
    pub async fn provider_checkpoint(
        &self,
        provider: &Id,
        stream: &Id,
        planned: &[SeriesKey],
    ) -> Result<Option<DateTime<Utc>>> {
        self.authorize_fetch(provider, planned)?;
        let result = sqlx::query_scalar("SELECT through_s FROM ingest_state WHERE provider=? AND stream=? AND provider IN (SELECT id FROM sources WHERE origin='provider')")
            .bind(provider.as_str()).bind(planned_stream(stream, planned)).fetch_optional(&self.readers).await?
            .map(utc_s).transpose()?;
        self.authorize_fetch(provider, planned)?;
        Ok(result)
    }

    fn provider_read_credit(&self, key: &SeriesKey) -> Option<Credit> {
        self.provider_credit(key, Operation::Retain)?;
        self.provider_credit(key, Operation::ReadApi)
    }

    /// Latest known observation for this delivery instant, optionally restricted to
    /// the specified knowledge time. No matching row is not a measured zero.
    pub async fn at(
        &self,
        key: &SeriesKey,
        at: DateTime<Utc>,
        as_of: Option<DateTime<Utc>>,
    ) -> Result<Option<StoredObservation>> {
        // All browser/API-readable raw values require display AND export.
        // Leave denied rows indistinguishable from absent rows.
        let synthetic_allowed = synthetic_provider(&key.provider);
        let provider_allowed = !synthetic_allowed && self.provider_read_credit(key).is_some();
        let now = Utc::now();
        let known_us = as_of.unwrap_or(now).min(now).timestamp_micros();
        let delivery = at.timestamp();
        // Native resolution is constant for a SeriesKey. Its lower bound avoids
        // scanning old intervals, including for delivery times in gaps.
        let row = sqlx::query(
            "SELECT o.*, s.origin FROM observations o
             JOIN series k ON k.id=o.series_id JOIN sources s ON s.id=k.provider
             WHERE o.series_id=? AND o.start_s>? AND o.start_s<=? AND o.end_s>?
               AND ((s.origin='synthetic' AND ?) OR (s.origin='provider' AND ?))
               AND o.seen_us<=? AND (o.published_us IS NULL OR o.published_us<=?)
             ORDER BY o.source_revision DESC, o.published_us DESC, o.seen_us DESC, o.local_revision DESC
             LIMIT 1",
        )
        .bind(key.db_id())
        .bind(delivery - i64::from(key.resolution_seconds.get()))
        .bind(delivery).bind(delivery).bind(synthetic_allowed).bind(provider_allowed).bind(known_us).bind(known_us)
        .fetch_optional(&self.readers).await?;
        let Some(r) = row else { return Ok(None) };
        let credit = if r.try_get::<&str, _>("origin")? == "provider" {
            let Some(credit) = self.provider_read_credit(key) else {
                return Ok(None);
            };
            Some(credit)
        } else {
            None
        };
        Ok(Some(decode_observation(key, r, credit)?))
    }

    /// The persisted HTTP catalog can expose only currently approved provider keys.
    /// No access to synthetic storage through this path.
    pub(crate) fn public_read_credit(&self, key: &SeriesKey) -> Option<Credit> {
        if synthetic_provider(&key.provider) {
            return None;
        }
        self.provider_read_credit(key)
    }

    /// Read a bounded aligned page of native delivery intervals in one SQL read.
    /// The optional return distinguishes a denied key from an authorized empty
    /// result to the catalog, without exposing restricted data. Callers must
    /// independently check policy again before publishing metadata or values.
    pub(crate) async fn public_history(
        &self,
        key: &SeriesKey,
        from: DateTime<Utc>,
        to: DateTime<Utc>,
        as_of: DateTime<Utc>,
    ) -> Result<Option<Vec<StoredObservation>>> {
        if self.public_read_credit(key).is_none() {
            return Ok(None);
        }
        let resolution = i64::from(key.resolution_seconds.get());
        if to <= from
            || (to - from).num_seconds() > resolution * 576
            || [from, to].iter().any(|t| {
                t.timestamp_subsec_nanos() != 0 || t.timestamp().rem_euclid(resolution) != 0
            })
        {
            return Err(DomainError::Interval.into());
        }
        let known_us = as_of.min(Utc::now()).timestamp_micros();
        let rows = sqlx::query(
            "SELECT o.*, s.origin FROM (
                SELECT o.*, ROW_NUMBER() OVER (
                    PARTITION BY start_s,end_s
                    ORDER BY source_revision DESC,published_us DESC,seen_us DESC,local_revision DESC
                ) AS rank
                FROM observations o
                WHERE series_id=? AND start_s>? AND start_s<? AND end_s>?
                  AND seen_us<=? AND (published_us IS NULL OR published_us<=?)
             ) o JOIN series k ON k.id=o.series_id JOIN sources s ON s.id=k.provider
             WHERE o.rank=1 AND s.origin='provider'
             ORDER BY o.start_s LIMIT 577",
        )
        .bind(key.db_id())
        .bind(from.timestamp() - resolution)
        .bind(to.timestamp())
        .bind(from.timestamp())
        .bind(known_us)
        .bind(known_us)
        .fetch_all(&self.readers)
        .await?;
        let Some(credit) = self.public_read_credit(key) else {
            return Ok(None);
        };
        if rows.len() > 576 {
            return Err(StoreError::Corrupt);
        }
        let mut result = Vec::with_capacity(rows.len());
        for r in rows {
            let item = decode_observation(key, r, Some(credit))?;
            let start = item.observation.interval.start().timestamp();
            // The configured pilot adapters supply aligned intervals. Do not
            // silently discard or shift an unexpected persisted interval.
            if start.rem_euclid(resolution) != 0 {
                return Err(StoreError::Corrupt);
            }
            result.push(item);
        }
        Ok(Some(result))
    }

    pub async fn close(self) {
        self.readers.close().await;
        self.writer.close().await
    }
}
fn decode_observation(
    key: &SeriesKey,
    r: sqlx::sqlite::SqliteRow,
    credit: Option<Credit>,
) -> Result<StoredObservation> {
    let value: Option<i64> = r.try_get("value_milli")?;
    let quantity = value.map(|v| match key.metric {
        Metric::DayAheadPrice { .. } => Quantity::PriceMilliPerMwh(v),
        Metric::DeliveredEnergy(_) => Quantity::EnergyMilliMwh(v),
        _ => Quantity::PowerMilliMw(v),
    });
    let o = Observation {
        series: key.clone(),
        interval: Interval::new(utc_s(r.try_get("start_s")?)?, utc_s(r.try_get("end_s")?)?)?,
        quantity,
        quality: parse_quality(r.try_get("quality")?)?,
        provenance: Provenance {
            origin: match r.try_get::<&str, _>("origin")? {
                "synthetic" => Origin::Synthetic,
                "provider" => Origin::Provider,
                _ => return Err(StoreError::Corrupt),
            },
            adapter_version: Id::new(r.try_get::<String, _>("adapter_version")?)?,
            rights_version: Id::new(r.try_get::<String, _>("rights_version")?)?,
            source_revision: r.try_get("source_revision")?,
            first_seen: utc_us(r.try_get("seen_us")?)?,
            published_at: r
                .try_get::<Option<i64>, _>("published_us")?
                .map(utc_us)
                .transpose()?,
        },
    };
    o.validate()?;
    Ok(StoredObservation {
        local_revision: r.try_get("local_revision")?,
        observation: o,
        credit,
    })
}

async fn insert(tx: &mut Tx<'_>, o: &Observation) -> Result<bool> {
    let s = &o.series;
    let f = s.fields();
    let id = s.db_id();
    if let Some(z) = f.zone {
        zone(tx, z).await?
    }
    if let Some(b) = f.border {
        zone(tx, b.a()).await?;
        zone(tx, b.b()).await?;
        sqlx::query("INSERT INTO borders(a,b) VALUES(?,?) ON CONFLICT DO NOTHING")
            .bind(b.a().as_str())
            .bind(b.b().as_str())
            .execute(&mut **tx)
            .await?;
    }
    sqlx::query("INSERT INTO series(id,provider,upstream_series,metric,zone,a,b,direction,currency,resolution_seconds) VALUES(?,?,?,?,?,?,?,?,?,?) ON CONFLICT(id) DO NOTHING")
        .bind(&id).bind(s.provider.as_str()).bind(s.upstream_series.as_str()).bind(f.metric).bind(f.zone.map(ZoneId::as_str))
        .bind(f.border.map(|b|b.a().as_str())).bind(f.border.map(|b|b.b().as_str())).bind(f.direction).bind(f.currency)
        .bind(i64::from(s.resolution_seconds.get())).execute(&mut **tx).await?;
    let p = &o.provenance;
    let start = o.interval.start().timestamp();
    let end = o.interval.end().timestamp();
    let published = p.published_at.map(|t| t.timestamp_micros());
    let rev = p.source_revision.map(i64::from);
    let qty = o.quantity.map(Quantity::scaled);
    let qual = quality_str(o.quality);
    // A native series cannot contain two different, overlapping delivery intervals.
    let overlap: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM observations WHERE series_id=?
         AND start_s>? AND start_s<? AND end_s>? AND start_s!=?)",
    )
    .bind(&id)
    .bind(start - i64::from(s.resolution_seconds.get()))
    .bind(end)
    .bind(start)
    .bind(start)
    .fetch_one(&mut **tx)
    .await?;
    if overlap {
        return Err(DomainError::Interval.into());
    }
    // When upstream gives no source time/revision, only the most recent content
    // can identify a repeated poll. A→B→A may legitimately occur. Tagged old
    // revisions, however, remain idempotent even when replayed after a correction.
    if rev.is_none() && published.is_some() {
        let duplicate: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM observations WHERE series_id=? AND start_s=?
             AND source_revision IS NULL AND published_us IS ? AND value_milli IS ?
             AND quality=? AND adapter_version=? AND rights_version=?)",
        )
        .bind(&id)
        .bind(start)
        .bind(published)
        .bind(qty)
        .bind(qual)
        .bind(p.adapter_version.as_str())
        .bind(p.rights_version.as_str())
        .fetch_one(&mut **tx)
        .await?;
        if duplicate {
            return Ok(false);
        }
    }
    let old = if rev.is_some() || published.is_some() {
        // A replay of an older normalization or rights policy must find that
        // exact version even when a newer row is already present. Equal tags
        // under different versions are distinct local revisions.
        sqlx::query(
            "SELECT value_milli,quality,published_us,source_revision,adapter_version,rights_version
             FROM observations WHERE series_id=? AND start_s=? AND source_revision IS ?
               AND (? IS NOT NULL OR published_us IS ?)
               AND adapter_version=? AND rights_version=?
             ORDER BY local_revision DESC LIMIT 1",
        )
        .bind(&id)
        .bind(start)
        .bind(rev)
        .bind(rev)
        .bind(published)
        .bind(p.adapter_version.as_str())
        .bind(p.rights_version.as_str())
        .fetch_optional(&mut **tx)
        .await?
    } else {
        sqlx::query(
            "SELECT value_milli,quality,published_us,source_revision,adapter_version,rights_version
             FROM observations WHERE series_id=? AND start_s=? ORDER BY local_revision DESC LIMIT 1",
        )
        .bind(&id).bind(start).fetch_optional(&mut **tx).await?
    };
    if let Some(r) = old {
        let same_version = r.try_get::<&str, _>("adapter_version")? == p.adapter_version.as_str()
            && r.try_get::<&str, _>("rights_version")? == p.rights_version.as_str();
        let same_value = r.try_get::<Option<i64>, _>("value_milli")? == qty
            && r.try_get::<&str, _>("quality")? == qual;
        let same_pub = r.try_get::<Option<i64>, _>("published_us")? == published;
        let same_rev = r.try_get::<Option<i64>, _>("source_revision")? == rev;
        if same_version && same_value && same_rev && same_pub {
            return Ok(false);
        }
        if rev.is_some() && same_rev && same_version {
            return Err(StoreError::Revision);
        }
    }
    sqlx::query("INSERT INTO observations(series_id,start_s,end_s,value_milli,quality,published_us,seen_us,source_revision,adapter_version,rights_version) VALUES(?,?,?,?,?,?,?,?,?,?)")
        .bind(&id).bind(start).bind(end).bind(qty).bind(qual).bind(published).bind(p.first_seen.timestamp_micros()).bind(rev)
        .bind(p.adapter_version.as_str()).bind(p.rights_version.as_str()).execute(&mut **tx).await?;
    Ok(true)
}
