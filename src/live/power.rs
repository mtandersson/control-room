//! Electricity production per type is served from storage while the selected
//! zone refreshes in the background. Frequency uses shared recent reads.
use super::catalog::{grid_entity, zone_id};
use super::gb;
use super::grid::{self, API, Series};
use super::net::{Fetch, Local, Post, allowed_in, iso, midnight, uncached, url};
use super::origins::{CONSUMPTION, Kind, Origin, Read, TypeSeries, described, origins};
use super::parts::{self, Partial, Parts};
use crate::error::{ApiError, Query};
use crate::rights::Credit;
use crate::rights::private_live::PRIVATE_LIVE_POWER_SCOPE;
use crate::store::Value as Interval;
use crate::store::{Answer, Fetched, Key, Measure, Status, Store, Value};
use axum::{Router, extract::State, response::Response, routing::get};
use chrono::{DateTime, Duration, NaiveDate, Utc};
use chrono_tz::Europe::Stockholm;
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicBool, Ordering};
use std::{
    collections::{BTreeMap, VecDeque},
    sync::{Arc, Mutex as SyncMutex},
};
use tokio::sync::{Mutex, watch};

/// How far back a zone's hours are read and shown.
pub(super) fn generation_hours(zone: &str) -> i64 {
    match zone {
        "AL" | "MK" | "NL" => DAILY_HOURS,
        _ => GENERATION_HOURS,
    }
}
const FREQUENCY: &str = "frequency.measurement.synchronous_area_frequency";
/// Minimum spacing between reads, per zone and for frequency.
const PRODUCTION_TTL: Duration = Duration::minutes(15);
const FREQUENCY_TTL: Duration = Duration::minutes(1);
/// After a failure the next request may try again this soon. The page asks as
/// soon as it may.
const PRODUCTION_RETRY: Duration = Duration::minutes(5);
/// Poll for a due or cold reading, never a zero-delay HTTP loop.
const REFRESH_POLL: Duration = Duration::seconds(5);
/// Bound a selected origin even if it involves multiple provider pages.
const SELECTED_LIMIT: std::time::Duration = std::time::Duration::from_secs(180);
/// Do not busy-loop when a zone has another collector holding its lock.
const SELECTED_PAUSE: std::time::Duration = std::time::Duration::from_millis(100);
const FREQUENCY_RETRY: Duration = Duration::minutes(1);
// Four areas, at most 48 routine requests an hour keyed or 24 without a key.
// A rolling 45-minute window catches late observations from the same existing
// source endpoint, not an assertion of older archive availability.
const FREQUENCY_UNATTENDED_KEYED: Duration = Duration::minutes(5);
const FREQUENCY_UNATTENDED_OPEN: Duration = Duration::minutes(10);
const FREQUENCY_UNATTENDED_RETRY: Duration = Duration::minutes(20);
pub(super) const GENERATION_HOURS: i64 = 30;
/// Albania and North Macedonia report a whole day at a time, during the next
/// morning. Just before that, their newest values are a day and a half old. The
/// Netherlands' own source is about as late.
const DAILY_HOURS: i64 = 60;
// Serve the oldest selectable hour from storage without extending upstream reads.
const TIMELINE_HOURS: i64 = 7 * 24 + 1;
const SETTLED_DAYS: i64 = 10;
/// Samples older than this are not shown.
const FREQUENCY_MINUTES: i64 = 45;
/// Sources publish down to every second; one sample per step is enough.
const SAMPLE_SECONDS: i64 = 10;
const PAGES: usize = 5;

use super::frequency_history::{self, AREAS};

pub(super) fn allowed(provider: &str, series: &str) -> Option<Credit> {
    allowed_in(PRIVATE_LIVE_POWER_SCOPE, provider, series)
}

/// Net production of one type over one complete day.
#[derive(Clone, Serialize)]
#[cfg_attr(test, derive(utoipa::ToSchema))]
#[cfg_attr(test, schema(as = ProductionDay))]
struct Day {
    /// The market day, in Swedish time.
    date: NaiveDate,
    /// Type of production, such as `hydro` or `wind`, in the source's own
    /// division.
    #[serde(rename = "type")]
    kind: String,
    /// Net production over the day in GWh.
    gwh: f64,
}

/// Full recent samples for the live view; one point per minute is also stored.
#[derive(Default)]
struct Samples {
    data: Vec<Value>,
    read: Option<Fetched>,
}

/// What a zone has stored of one dataset.
struct Dataset<T> {
    data: Vec<T>,
    read: Option<Fetched>,
    unverified_hours: std::collections::BTreeSet<i64>,
}
impl<T> Default for Dataset<T> {
    fn default() -> Self {
        Self {
            data: Vec::new(),
            read: None,
            unverified_hours: Default::default(),
        }
    }
}

/// In the order they are served.
fn measures(kind: Kind) -> &'static [Measure] {
    match kind {
        Kind::Generation => &[Measure::Generation],
        Kind::Consumption => &[Measure::StorageLoad, Measure::Load],
        Kind::Settled => &[Measure::SettledGeneration],
    }
}

/// What a zone's origins of one kind come to.
#[derive(Default)]
struct Part {
    /// The zone's own source has been added.
    own: bool,
    read: Option<Fetched>,
    data: Vec<TypeSeries>,
    partial: Vec<Partial>,
}
impl Part {
    fn status(&self, online: bool) -> Status {
        let values = !self.data.is_empty() || !self.partial.is_empty();
        match self.read {
            Some(read) if read.failed && values => Status::Stale,
            None if self.own && online => Status::Pending,
            None if values => Status::Ok, // Another approved collector populated storage.
            _ => Fetched::status(self.read),
        }
    }

    /// Adds the next origin and tells whether anything of it is used.
    fn add(&mut self, origin: &Origin, found: Dataset<TypeSeries>) -> bool {
        // One that follows stands for the state only when it is all there is.
        if !origin.follows && !self.own {
            self.own = true;
            self.read = found.read;
        } else if self.data.is_empty() && !found.data.is_empty() {
            self.read = found.read;
        }
        let failed = found.read.filter(|read| read.failed);
        let mut used = false;
        for mut series in found.data {
            let who = origin.without(&series.kind);
            if origin.follows {
                let own = self.data.iter().find(|s| s.kind == series.kind);
                if let Some(end) = own.and_then(|s| s.points.last()).map(|p| p.end) {
                    series.points.retain(|p| p.start >= end);
                } else if origin.kind == Kind::Generation && !self.data.is_empty() {
                    // The zone's own source has all of it, so it is in another type.
                    continue;
                }
            }
            if series.points.is_empty() {
                continue;
            }
            used = true;
            match who {
                None if !origin.follows => self.data.push(series),
                who => self.partial.push(Partial {
                    kind: series.kind,
                    points: series.points,
                    missing: who.into_iter().collect(),
                }),
            }
        }
        if used && failed.is_some() {
            self.read = failed;
        }
        used
    }
}

/// One type's values from the sources chosen for them.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[cfg_attr(test, derive(utoipa::ToSchema))]
#[cfg_attr(test, schema(as = TypeSeries))]
struct Shown {
    /// Type of production, such as `nuclear` or `wind_onshore`. For consumption
    /// `load`, or the storage that took power in.
    #[serde(rename = "type")]
    kind: String,
    /// Average power in MW, oldest first. An interval that is not reported is
    /// left out, never zero.
    points: Vec<Interval>,
    /// Set where some of the values are from a second source or lack someone.
    /// Omitted when all are the zone's own and complete.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, schema(value_type = Rest))]
    partial: Option<Rest>,
}
/// From when a series is from a second source or lacks someone.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[cfg_attr(test, derive(utoipa::ToSchema))]
#[cfg_attr(test, schema(as = PartialFrom))]
struct Rest {
    /// The first of the values it is about. All that follow are the same.
    from: DateTime<Utc>,
    /// Whose production or consumption the values leave out. Empty when nobody
    /// is known to be missing.
    missing: Vec<&'static str>,
}

/// Every type once, with what follows after its own figures.
fn shown(own: Vec<TypeSeries>, rest: Vec<Partial>) -> Vec<Shown> {
    let whole = |s: TypeSeries| Shown {
        kind: s.kind,
        points: s.points,
        partial: None,
    };
    let mut all: Vec<Shown> = own.into_iter().map(whole).collect();
    for part in rest {
        let Some(first) = part.points.first() else {
            continue;
        };
        let partial = Some(Rest {
            from: first.start,
            missing: part.missing,
        });
        match all.iter_mut().find(|s| s.kind == part.kind) {
            Some(series) => {
                series.points.extend(part.points);
                series.partial = partial;
            }
            None => all.push(Shown {
                kind: part.kind,
                points: part.points,
                partial,
            }),
        }
    }
    all
}

/// Sums to market days. A day with any interval missing is left out.
fn days(kind: &str, points: &[Value]) -> Vec<Day> {
    let mut sums: BTreeMap<NaiveDate, (Duration, f64)> = BTreeMap::new();
    for p in points {
        let date = p.start.with_timezone(&Stockholm).date_naive();
        let sum = sums.entry(date).or_insert((Duration::zero(), 0.0));
        let length = p.end - p.start;
        sum.0 += length;
        sum.1 += p.value * length.num_seconds() as f64 / 3600.0;
    }
    sums.into_iter()
        .filter(|&(date, (covered, _))| {
            covered == midnight(date + Duration::days(1)) - midnight(date)
        })
        .map(|(date, (_, mwh))| Day {
            date,
            kind: kind.to_owned(),
            gwh: mwh / 1000.0,
        })
        .collect()
}

/// Name and provider of every series that the zone has.
pub(super) async fn listing(fetch: &Fetch, entity: &str) -> Option<Vec<(String, String)>> {
    #[derive(Deserialize)]
    struct Listing {
        id: String,
        timeseries: Vec<Item>,
    }
    #[derive(Deserialize)]
    struct Item {
        name: String,
        provider: String,
    }
    let body = fetch(url(&format!("{API}/entities/{entity}/timeseries"), &[])).await?;
    let listing: Listing = serde_json::from_slice(&body).ok()?;
    let names = listing.timeseries.into_iter();
    (listing.id == entity).then(|| names.map(|i| (i.name, i.provider)).collect())
}

/// eSett is confirmed to publish settled power for the four Swedish zones.
/// Keep existing on-demand coverage elsewhere, but do not probe unsupported
/// settled datasets throughout Europe every background round.
pub(super) fn unattended(zone: &str, kind: Kind) -> bool {
    kind != Kind::Settled
        || matches!(
            zone,
            "SE1" | "SE2" | "SE3" | "SE4" | "SE_1" | "SE_2" | "SE_3" | "SE_4"
        )
}

fn refresh_range(zone: &str, kind: Kind, now: DateTime<Utc>) -> (DateTime<Utc>, DateTime<Utc>) {
    if kind == Kind::Settled {
        let today = now.with_timezone(&Stockholm).date_naive();
        (
            midnight(today - Duration::days(SETTLED_DAYS)),
            midnight(today),
        )
    } else {
        (now - Duration::hours(generation_hours(zone)), now)
    }
}

fn national(data: &[TypeSeries]) -> Vec<(&str, DateTime<Utc>)> {
    data.iter()
        .filter_map(|s| Some((s.kind.as_str(), s.points.last()?.end)))
        .collect()
}

type Listings = BTreeMap<String, Option<Vec<(String, String)>>>;

struct SelectedJob {
    entity: String,
    // Reuse listing results for this visit, even across fair queue turns.
    listed: Listings,
    next_origin: usize,
    next_part: usize,
}

/// Canonical entities are bounded by the map catalog. One queued or active
/// entry per entity; a turn that needs more work goes to the back of the FIFO.
#[derive(Default)]
struct SelectedQueue {
    pending: VecDeque<SelectedJob>,
    active: Option<String>,
    running: bool,
}

pub(super) struct Power {
    fetch: Fetch,
    post: Post,
    /// One lock per zone, so that two requests do not read the same and a slow
    /// read holds up only its own zone.
    reading: Arc<Mutex<BTreeMap<String, Arc<Mutex<()>>>>>,
    foreground: watch::Sender<usize>,
    /// Coalesced targeted refresh queue; at most one provider origin per turn.
    selected: Arc<SyncMutex<SelectedQueue>>,
    batch_limit: usize,
    /// One lock per area, so a hanging source holds up only its own.
    frequency: Arc<[Mutex<Samples>; AREAS.len()]>,
    store: Store,
    parts: Arc<Parts>,
}

fn power_series(origin: &Origin, zone: &str, read: Read) -> (bool, Vec<(Key, Vec<Value>)>) {
    let partial = !read.failed.is_empty();
    let series = read.series.into_iter().map(|s| {
        let served = CONSUMPTION.iter().find(|(grid, _)| *grid == s.kind);
        let (measure, variant) = match (origin.kind, served) {
            (Kind::Consumption, Some((_, "load"))) => (Measure::Load, String::new()),
            (Kind::Consumption, Some((_, name))) => (Measure::StorageLoad, (*name).to_owned()),
            (Kind::Consumption, None) => (Measure::StorageLoad, s.kind),
            (Kind::Generation, _) => (Measure::Generation, s.kind),
            (Kind::Settled, _) => (Measure::SettledGeneration, s.kind),
        };
        let key = Key {
            measure,
            area: origin.area(zone),
            variant,
            source: origin.source,
            unit: "MW",
        };
        (key, s.points)
    });
    (partial, series.collect())
}

/// Foreground callers can cancel a low-priority origin read, including while
/// it awaits the upstream provider. Dropping the guard always releases interest.
struct Foreground(watch::Sender<usize>);
impl Drop for Foreground {
    fn drop(&mut self) {
        self.0.send_modify(|count| *count -= 1);
    }
}

impl Power {
    pub(super) fn new(fetch: Fetch, post: Post, store: Store, entsoe: bool) -> Self {
        Self {
            parts: Arc::new(Parts::new(fetch.clone(), store.clone(), entsoe)),
            fetch,
            post,
            reading: Arc::default(),
            foreground: watch::Sender::default(),
            selected: Arc::default(),
            batch_limit: usize::MAX,
            frequency: Default::default(),
            store,
        }
    }

    fn foreground(&self) -> Foreground {
        self.foreground.send_modify(|count| *count += 1);
        Foreground(self.foreground.clone())
    }

    async fn zone_lock(&self, entity: &str) -> Arc<Mutex<()>> {
        self.reading
            .lock()
            .await
            .entry(entity.to_owned())
            .or_default()
            .clone()
    }

    /// The same storage and zone locks, with a stricter network reader.
    pub(super) fn background_reader(&self, fetch: Fetch, post: Post, keyed: bool) -> Self {
        Self {
            fetch,
            post,
            reading: self.reading.clone(),
            foreground: self.foreground.clone(),
            selected: self.selected.clone(),
            batch_limit: if keyed { 8 } else { 2 },
            frequency: self.frequency.clone(),
            store: self.store.clone(),
            parts: self.parts.clone(),
        }
    }

    /// One eligible origin, no interactive response assembly. Pacing deferral
    /// does not invalidate live data.
    pub(super) async fn background_origin(
        &self,
        entity: &str,
        zone: &str,
        origin: &Origin,
        deferred: &AtomicBool,
    ) -> Result<bool, sqlx::Error> {
        deferred.store(false, Ordering::Relaxed);
        if self.store.is_read_only()
            || !unattended(zone, origin.kind)
            || allowed(origin.source, origin.rights).is_none()
        {
            return Ok(false);
        }
        let mut foreground = self.foreground.subscribe();
        if *foreground.borrow() != 0 {
            deferred.store(true, Ordering::Relaxed);
            return Ok(false);
        }
        let lock = self.zone_lock(entity).await;
        let Ok(_only) = lock.try_lock() else {
            deferred.store(true, Ordering::Relaxed);
            return Ok(false);
        };
        let now = Utc::now();
        let read = self.store.fetched(&origin.job(zone)).await?;
        // Interactive requests still keep their own short retry period.
        if !Fetched::due(read, now, PRODUCTION_TTL, Duration::hours(1)) {
            return Ok(false);
        }
        let (from, to) = refresh_range(zone, origin.kind, now);
        let answer = async {
            let mut listed = BTreeMap::new();
            self.read_origin(entity, origin, &mut listed, from, to)
                .await
        };
        let result = tokio::select! {
            biased;
            _ = foreground.wait_for(|count| *count != 0) => {
                deferred.store(true, Ordering::Relaxed);
                return Ok(false);
            },
            result = answer => result,
        };
        if deferred.load(Ordering::Relaxed)
            || *foreground.borrow() != 0
            || allowed(origin.source, origin.rights).is_none()
        {
            return Ok(false);
        }
        self.keep(origin, zone, result, Utc::now()).await;
        if zone == parts::ZONE && origin.kind == Kind::Generation {
            // Operator fallback is also collected without an open panel.
            tokio::select! {
                biased;
                _ = foreground.wait_for(|count| *count != 0) => {},
                result = self.refresh_parts(zone, Utc::now(), None) => { result?; },
            }
        }
        Ok(true)
    }

    pub(super) fn foreground_interest(&self) -> watch::Receiver<usize> {
        self.foreground.subscribe()
    }

    #[cfg(test)]
    pub(super) fn test_foreground_sender(&self) -> watch::Sender<usize> {
        self.foreground.clone()
    }

    /// A historical chunk has its own persisted job. A background failure must
    /// not invalidate or advance the normal live refresh's timestamp.
    pub(super) async fn historical_origin(
        &self,
        entity: &str,
        zone: &str,
        origin: &Origin,
        job: &str,
        range: super::backfill::Range,
        deferred: &AtomicBool,
    ) -> Result<bool, sqlx::Error> {
        deferred.store(false, Ordering::Relaxed);
        if self.store.is_read_only()
            || origin.kind == Kind::Settled
            || allowed(origin.source, origin.rights).is_none()
        {
            return Ok(false);
        }
        let mut foreground = self.foreground_interest();
        if *foreground.borrow() != 0 {
            deferred.store(true, Ordering::Relaxed);
            return Ok(false);
        }
        let lock = self.zone_lock(entity).await;
        let Ok(_only) = lock.try_lock() else {
            deferred.store(true, Ordering::Relaxed);
            return Ok(false);
        };
        let answer = async {
            let mut listed = BTreeMap::new();
            let to = if origin.provider == "elexon" && origin.kind == Kind::Generation {
                super::backfill::fuelinst_publication_end(range.to, Utc::now())
            } else {
                range.to
            };
            self.read_origin(entity, origin, &mut listed, range.from, to)
                .await
        };
        let result = tokio::select! {
            biased;
            _ = foreground.wait_for(|count| *count != 0) => {
                deferred.store(true, Ordering::Relaxed);
                return Ok(false);
            },
            result = answer => result,
        };
        if super::backfill::discard_after_read(
            deferred,
            *foreground.borrow(),
            allowed(origin.source, origin.rights).is_some(),
        ) {
            return Ok(false);
        }
        super::backfill::save(
            &self.store,
            job,
            range,
            result.map(|read| power_series(origin, zone, read)),
        )
        .await;
        Ok(true)
    }

    /// Many series over one range in one request, following pages. Returns
    /// each series' type and values; only requested series are accepted.
    async fn many(
        &self,
        entity: &str,
        origin: &Origin,
        names: &[(String, String)],
        from: DateTime<Utc>,
        to: DateTime<Utc>,
    ) -> Option<Read> {
        let wanted: Vec<&str> = names
            .iter()
            .filter(|(name, provider)| origin.kind_of(name, provider).is_some())
            .map(|(name, _)| name.as_str())
            .collect();
        if wanted.is_empty() {
            return Some(Read::default());
        }
        let mut all = Read::default();
        for batch in wanted.chunks(self.batch_limit) {
            match self.many_batch(entity, origin, batch, from, to).await {
                Some(read) => {
                    all.series.extend(read.series);
                    all.failed.extend(read.failed);
                }
                // Independent fuel series that answered in an earlier batch
                // still have valid intervals. Composite origins shape them
                // after the full read (and fail closed if a part is required).
                None if self.batch_limit != usize::MAX => {
                    all.failed.extend(
                        batch
                            .iter()
                            .filter_map(|name| origin.kind_of(name, origin.provider))
                            .map(str::to_owned),
                    );
                }
                None => return None,
            }
        }
        if all.series.is_empty() && !all.failed.is_empty() {
            return None;
        }
        Some(all)
    }

    async fn many_batch(
        &self,
        entity: &str,
        origin: &Origin,
        wanted: &[&str],
        from: DateTime<Utc>,
        to: DateTime<Utc>,
    ) -> Option<Read> {
        #[derive(Deserialize)]
        struct Page {
            series: Vec<Series>,
            next: Option<String>,
        }
        let provider = origin.provider;
        let mut query = serde_json::json!({
            "start": iso(from),
            "end": iso(to),
            "series": wanted
                .iter()
                .map(|name| serde_json::json!({"entity": entity, "name": name, "provider": provider}))
                .collect::<Vec<_>>(),
        });
        let mut found: BTreeMap<String, grid::Slots> = BTreeMap::new();
        let mut failed = Vec::new();
        for _ in 0..PAGES {
            let body = (self.post)(
                url(&format!("{API}/timeseries/values"), &[]),
                serde_json::to_vec(&query).ok()?,
            )
            .await?;
            let page: Page = serde_json::from_slice(&body).ok()?;
            for series in page.series {
                if series.entity != entity
                    || series.provider != provider
                    || !wanted.contains(&series.name.as_str())
                {
                    return None;
                }
                let kind = origin.kind_of(&series.name, provider)?.to_owned();
                if series.failed() {
                    failed.push(kind);
                    continue;
                }
                // A series without values here carries no unit to check.
                if series.is_empty() {
                    continue;
                }
                found
                    .entry(kind)
                    .or_default()
                    .extend(series.slots(origin.unit)?)?;
            }
            match page.next {
                Some(next) => query["cursor"] = next.into(),
                None => {
                    return Some(Read {
                        series: found
                            .into_iter()
                            .map(|(kind, slots)| {
                                Some(TypeSeries {
                                    kind,
                                    points: origin.in_mw(slots.values()?),
                                })
                            })
                            .collect::<Option<_>>()?,
                        failed,
                    });
                }
            }
        }
        None
    }

    /// Read all due datasets as a fixture helper. Production uses fair turns.
    #[cfg(test)]
    async fn refresh(&self, entity: &str, now: DateTime<Utc>) -> Result<(), sqlx::Error> {
        let zone = zone_id(entity).unwrap_or(entity);
        let mut listed = BTreeMap::new();
        for origin in origins(zone) {
            let read = self.store.fetched(&origin.job(zone)).await?;
            if allowed(origin.source, origin.rights).is_none()
                || !Fetched::due(read, now, PRODUCTION_TTL, PRODUCTION_RETRY)
            {
                continue;
            }
            let (from, to) = refresh_range(zone, origin.kind, now);
            let read = self
                .read_origin(entity, origin, &mut listed, from, to)
                .await;
            self.keep(origin, zone, read, Utc::now()).await;
        }
        Ok(())
    }

    /// Compute the newest stored national values for the operator fallback.
    async fn refresh_parts(
        &self,
        zone: &str,
        now: DateTime<Utc>,
        next_part: Option<&mut usize>,
    ) -> Result<bool, sqlx::Error> {
        if zone != parts::ZONE {
            return Ok(false);
        }
        let mut generation = Part::default();
        let from = now - Duration::hours(generation_hours(zone));
        for origin in origins(zone).iter().filter(|o| o.kind == Kind::Generation) {
            let found = self.stored(origin, zone, from, now).await?;
            generation.add(origin, found);
        }
        if generation.read.is_some_and(|r| r.succeeded.is_some()) || !generation.data.is_empty() {
            let national = national(&generation.data);
            if let Some(next) = next_part {
                return self.parts.refresh_one(&national, now, next).await;
            }
            self.parts.refresh(&national, now).await?;
        }
        Ok(false)
    }

    /// Queue a due zone without waiting on provider work. Repeated polls of
    /// an active or queued zone coalesce, and a different zone gets a fair turn.
    fn schedule_refresh(self: &Arc<Self>, entity: String) {
        if self.store.is_read_only() {
            return;
        }
        let mut queue = self.selected.lock().expect("only short queue operations");
        if queue.active.as_ref() == Some(&entity)
            || queue.pending.iter().any(|job| job.entity == entity)
        {
            return;
        }
        queue.pending.push_back(SelectedJob {
            entity,
            listed: Listings::new(),
            next_origin: 0,
            next_part: 0,
        });
        if !queue.running {
            queue.running = true;
            let service = self.clone();
            tokio::spawn(service.run_selected());
        }
    }

    async fn run_selected(self: Arc<Self>) {
        loop {
            let mut job = {
                let mut queue = self.selected.lock().expect("only short queue operations");
                let Some(job) = queue.pending.pop_front() else {
                    queue.running = false;
                    return;
                };
                queue.active = Some(job.entity.clone());
                job
            };
            let more = match self.selected_turn(&mut job).await {
                Ok(more) => more,
                Err(error) => {
                    eprintln!("Selected-zone refresh: cannot read local state: {error}");
                    false
                }
            };
            {
                let mut queue = self.selected.lock().expect("only short queue operations");
                queue.active = None;
                if more {
                    queue.pending.push_back(job);
                }
            }
            tokio::time::sleep(SELECTED_PAUSE).await;
        }
    }

    /// At most one origin or one German fuel's operator group per turn. The
    /// selected reader has the existing interactive Grid pacing priority, but
    /// it does not cancel other zones' unattended jobs: nobody is waiting on
    /// this network work to receive an HTTP response.
    async fn selected_turn(&self, job: &mut SelectedJob) -> Result<bool, sqlx::Error> {
        let lock = self.zone_lock(&job.entity).await;
        let Ok(_only) = lock.try_lock() else {
            return Ok(true);
        };
        let now = Utc::now();
        let zone = zone_id(&job.entity).unwrap_or(&job.entity);
        while let Some(origin) = origins(zone).get(job.next_origin) {
            // Every origin is considered once per visit, even if an earlier
            // slow failure becomes due again while other zones take turns.
            job.next_origin += 1;
            if allowed(origin.source, origin.rights).is_none() {
                continue;
            }
            let previous = self.store.fetched(&origin.job(zone)).await?;
            if !Fetched::due(previous, now, PRODUCTION_TTL, PRODUCTION_RETRY) {
                continue;
            }
            let (from, to) = refresh_range(zone, origin.kind, now);
            let result = tokio::time::timeout(
                SELECTED_LIMIT,
                self.read_origin(&job.entity, origin, &mut job.listed, from, to),
            )
            .await
            .unwrap_or(None);
            if allowed(origin.source, origin.rights).is_some() {
                self.keep(origin, zone, result, Utc::now()).await;
            }
            return Ok(true);
        }
        self.refresh_parts(zone, now, Some(&mut job.next_part))
            .await
    }

    async fn read_origin(
        &self,
        entity: &str,
        origin: &Origin,
        listed: &mut Listings,
        from: DateTime<Utc>,
        to: DateTime<Utc>,
    ) -> Option<Read> {
        match origin.provider {
            "elexon" => self.british(origin.kind, from, to).await,
            _ => self.listed(entity, origin, listed, from, to).await,
        }
    }

    /// Every entity of an origin, each listed at most once.
    async fn listed(
        &self,
        entity: &str,
        origin: &Origin,
        listed: &mut Listings,
        from: DateTime<Utc>,
        to: DateTime<Utc>,
    ) -> Option<Read> {
        let mut parts = Vec::new();
        for entity in origin.entities(entity) {
            if !listed.contains_key(entity) {
                listed.insert(entity.to_owned(), listing(&self.fetch, entity).await);
            }
            let names = listed.get(entity)?.as_ref()?;
            parts.push(self.many(entity, origin, names, from, to).await?);
        }
        origin.shaped(parts)
    }

    async fn british(&self, kind: Kind, from: DateTime<Utc>, to: DateTime<Utc>) -> Option<Read> {
        let kinds = match kind {
            Kind::Generation => gb::generation(&self.fetch, from, to).await?,
            _ => [(
                "total_load".into(),
                gb::demand(&self.fetch, from, to).await?,
            )]
            .into(),
        };
        let value = |(start, end, value)| Value::new(start, end, value);
        let series = kinds.into_iter().map(|(kind, points)| TypeSeries {
            kind,
            points: points.into_iter().map(value).collect(),
        });
        Some(Read {
            series: series.collect(),
            failed: Vec::new(),
        })
    }

    /// Stores a read. A type that failed keeps its earlier values.
    async fn keep(&self, origin: &Origin, zone: &str, read: Option<Read>, now: DateTime<Utc>) {
        let job = origin.job(zone);
        let Some(read) = read else {
            return self.store.save_failure(&job, now).await;
        };
        let (partial, series) = power_series(origin, zone, read);
        let answer = Answer {
            partial,
            ..Answer::new(&job, series)
        };
        self.store.save(answer, now).await;
    }

    /// What is stored per type from `from`, unless the grant has ended.
    async fn stored(
        &self,
        origin: &Origin,
        zone: &str,
        from: DateTime<Utc>,
        now: DateTime<Utc>,
    ) -> Result<Dataset<TypeSeries>, sqlx::Error> {
        let mut found = Dataset::default();
        if allowed(origin.source, origin.rights).is_none() {
            return Ok(found);
        }
        found.read = self.store.fetched(&origin.job(zone)).await?;
        // Other approved jobs can have populated the same stored series before
        // this origin's rolling-window job has ever succeeded.
        let area = origin.area(zone);
        for &measure in measures(origin.kind) {
            for mut series in self.store.read_raw(measure, &area, from, now).await? {
                if series.source != origin.source {
                    continue;
                }
                if origin.kind != Kind::Settled {
                    for p in series.values.iter().filter(|v| v.legacy_unverified) {
                        let first = p.start.max(from).timestamp().div_euclid(3600) * 3600;
                        let end = p.end.min(now).timestamp();
                        found.unverified_hours.extend((first..end).step_by(3600));
                    }
                }
                series.values.retain(|v| {
                    !v.legacy_unverified
                        && v.start >= from
                        && (origin.kind == Kind::Settled || v.end - v.start <= Duration::hours(1))
                });
                if series.source == origin.source && !series.values.is_empty() {
                    found.data.push(TypeSeries {
                        kind: match measure {
                            Measure::Load => "load".to_owned(),
                            _ => series.variant,
                        },
                        points: series.values,
                    });
                }
            }
        }
        Ok(found)
    }

    async fn production(
        &self,
        id: String,
        entity: String,
        timeline: bool,
    ) -> Result<Production, sqlx::Error> {
        let now = Utc::now();
        let online = !self.store.is_read_only();

        let zone = zone_id(&entity).unwrap_or(&entity);
        let hours = now
            - Duration::hours(if timeline {
                TIMELINE_HOURS
            } else {
                generation_hours(zone)
            });
        let today = now.with_timezone(&Stockholm).date_naive();
        let first = midnight(today - Duration::days(SETTLED_DAYS));
        let mut generation = Part::default();
        let mut consumption = Part::default();
        let mut settled = Part::default();
        let (mut sources, mut waits) = (Vec::new(), Vec::new());
        let mut unverified_hours = std::collections::BTreeSet::new();
        for origin in origins(zone) {
            if allowed(origin.source, origin.rights).is_none() {
                continue;
            }
            let (part, from) = match origin.kind {
                Kind::Generation => (&mut generation, hours),
                Kind::Consumption => (&mut consumption, hours),
                Kind::Settled => (&mut settled, first),
            };
            let found = self.stored(origin, zone, from, now).await?;
            unverified_hours.extend(found.unverified_hours.iter().copied());
            if online {
                waits.push(found.read.map_or(Duration::zero(), |r| {
                    r.left(now, PRODUCTION_TTL, PRODUCTION_RETRY)
                }));
            }
            if part.add(origin, found) {
                sources.extend(allowed(origin.source, origin.rights));
            }
        }
        let mut all: Vec<Day> = settled
            .data
            .iter()
            .flat_map(|s| days(&s.kind, &s.points))
            .collect();
        all.sort_by(|a, b| (a.date, &a.kind).cmp(&(b.date, &b.kind)));
        // Until it has been read, the national figure may still come.
        let known =
            generation.read.is_some_and(|r| r.succeeded.is_some()) || !generation.data.is_empty();
        let parts::Sums {
            partial: mut sums,
            left: parts_left,
            credit,
        } = if zone == parts::ZONE && known {
            self.parts
                .instead_of(&national(&generation.data), now)
                .await?
        } else {
            parts::Sums::default()
        };
        sources.extend(credit);
        let generation_status = generation.status(online);
        sums.append(&mut generation.partial);
        let (generation_name, generation_note) = described(zone);
        Ok(Production {
            mode: "private-live-production",
            generated_at: now,
            next_change_ms: waits
                .into_iter()
                .chain(parts_left)
                .min()
                .unwrap_or(PRODUCTION_RETRY)
                .max(REFRESH_POLL)
                .num_milliseconds(),
            zone: id,
            generation_name,
            generation_note,
            generation_status,
            generation_fetched_at: generation.read.and_then(|r| r.succeeded),
            generation: shown(generation.data, sums),
            unverified_hours: Some(unverified_hours.into_iter().collect()),
            consumption_status: consumption.status(online),
            consumption: shown(consumption.data, consumption.partial),
            settled_status: settled.status(online),
            settled: all,
            sources,
        })
    }

    async fn samples(&self, area: &str, provider: &str, now: DateTime<Utc>) -> Option<Vec<Value>> {
        let entity = format!("sync:{area}");
        let wanted = grid::Wanted {
            entity: &entity,
            name: FREQUENCY,
            provider,
            unit: "Hz",
        };
        let from = now - Duration::minutes(FREQUENCY_MINUTES);
        let values = grid::samples(&self.fetch, wanted, from, now).await?;
        let mut steps = BTreeMap::new();
        for value in values.into_iter().filter(|v| {
            v.start >= from
                && v.start <= now
                && v.value > 0.0
                && v.value < 1000.0
                && v.end > v.start
                && v.end - v.start <= Duration::minutes(1)
        }) {
            steps.insert(value.start.timestamp().div_euclid(SAMPLE_SECONDS), value);
        }
        Some(steps.into_values().collect())
    }

    /// One actual answer from the approved rolling window. Both readers share
    /// this state and the same persisted attempt marker; a failed/empty read
    /// never fabricates historical coverage or erases previously stored data.
    async fn keep_frequency(
        &self,
        index: usize,
        slot: &mut Samples,
        result: Option<Vec<Value>>,
        now: DateTime<Utc>,
    ) {
        let (id, _, rights) = AREAS[index];
        if self.store.is_read_only() || !frequency_history::can_collect(rights) {
            return;
        }
        let saved = match result {
            Some(samples) => {
                let saved = frequency_history::save(&self.store, id, rights, &samples, now).await;
                slot.data = samples;
                saved
            }
            None => false,
        };
        if !saved && frequency_history::can_collect(rights) {
            self.store
                .save_failure(&frequency_history::job(id, rights), now)
                .await;
        }
        slot.read = Some(Fetched {
            attempted: now,
            succeeded: if saved {
                Some(now)
            } else {
                slot.read.and_then(|r| r.succeeded)
            },
            failed: !saved,
            covered: None,
        });
    }

    /// One low-priority rolling frequency read. Foreground reads take the
    /// same area lock and can cancel the request (including waiting for pace).
    /// Deferral and shutdown are not failed source attempts.
    pub(super) async fn background_frequency(
        &self,
        index: usize,
        keyed: bool,
        deferred: &AtomicBool,
    ) -> Result<bool, sqlx::Error> {
        deferred.store(false, Ordering::Relaxed);
        let (id, provider, rights) = AREAS[index];
        if self.store.is_read_only() || !frequency_history::can_collect(rights) {
            return Ok(false);
        }
        let mut foreground = self.foreground_interest();
        if *foreground.borrow() != 0 {
            deferred.store(true, Ordering::Relaxed);
            return Ok(false);
        }
        let Ok(mut slot) = self.frequency[index].try_lock() else {
            deferred.store(true, Ordering::Relaxed);
            return Ok(false);
        };
        let now = Utc::now();
        let ttl = if keyed {
            FREQUENCY_UNATTENDED_KEYED
        } else {
            FREQUENCY_UNATTENDED_OPEN
        };
        // Persisted attempts maintain pacing across restarts. In-memory
        // attempts also matter if the previous write failed.
        let stored = self
            .store
            .fetched(&frequency_history::job(id, rights))
            .await?;
        let read = [stored, slot.read]
            .into_iter()
            .flatten()
            .max_by_key(|r| r.attempted);
        if !Fetched::due(read, now, ttl, FREQUENCY_UNATTENDED_RETRY) {
            return Ok(false);
        }
        let result = tokio::select! {
            biased;
            _ = foreground.wait_for(|count| *count != 0) => {
                deferred.store(true, Ordering::Relaxed);
                return Ok(false);
            },
            result = self.samples(id, provider, now) => result,
        };
        if deferred.load(Ordering::Relaxed)
            || *foreground.borrow() != 0
            || !frequency_history::can_collect(rights)
        {
            return Ok(false);
        }
        self.keep_frequency(index, &mut slot, result, now).await;
        Ok(true)
    }

    async fn area(&self, index: usize, now: DateTime<Utc>) -> (Area, Option<Credit>) {
        let (id, provider, rights) = AREAS[index];
        let mut slot = self.frequency[index].lock().await;
        let credit = allowed(rights, "frequency");
        if !self.store.is_read_only()
            && credit.is_some()
            && frequency_history::can_collect(rights)
            && Fetched::due(slot.read, now, FREQUENCY_TTL, FREQUENCY_RETRY)
        {
            let result = self.samples(id, provider, now).await;
            self.keep_frequency(index, &mut slot, result, now).await;
        }
        // The review may have expired while waiting for the provider.
        let credit = allowed(rights, "frequency");
        let samples: Vec<Sample> = slot
            .data
            .iter()
            .filter(|v| {
                credit.is_some()
                    && v.start <= now
                    && now - v.start < Duration::minutes(FREQUENCY_MINUTES)
            })
            .map(|v| Sample {
                at: v.start,
                hz: v.value,
            })
            .collect();
        let credit = credit.filter(|_| !samples.is_empty());
        let area = Area {
            id,
            status: if samples.is_empty() {
                Status::Unavailable
            } else {
                Fetched::status(slot.read)
            },
            latest: samples.last().copied(),
            samples,
        };
        (area, credit)
    }

    async fn frequency(&self) -> Frequency {
        let _foreground = self.foreground();
        let now = Utc::now();
        let read =
            futures_util::future::join_all((0..AREAS.len()).map(|i| self.area(i, now))).await;
        let (areas, credits): (Vec<_>, Vec<_>) = read.into_iter().unzip();
        Frequency {
            mode: "private-live-frequency",
            generated_at: now,
            next_change_ms: FREQUENCY_TTL.num_milliseconds(),
            areas,
            sources: credits.into_iter().flatten().collect(),
        }
    }
}

/// Production and consumption of a zone.
#[derive(Serialize)]
#[cfg_attr(test, derive(utoipa::ToSchema))]
pub(super) struct Production {
    #[cfg_attr(test, schema(schema_with = super::api::private_live_production))]
    mode: &'static str,
    /// When the answer was put together.
    generated_at: DateTime<Utc>,
    /// When to ask again, in milliseconds from now.
    next_change_ms: i64,
    /// The zone as named in the request.
    zone: String,
    /// Where the production is from, for people.
    generation_name: &'static str,
    /// What to know of the figures, for people. Null when there is nothing.
    #[cfg_attr(test, schema(required = true))]
    generation_note: Option<&'static str>,
    /// How the reads of production are doing.
    generation_status: Status,
    /// When the source last answered. Null when it never has.
    #[cfg_attr(test, schema(required = true))]
    generation_fetched_at: Option<DateTime<Utc>>,
    /// Actual production per type. Types can end at different times. A type
    /// that the zone does not report is left out.
    generation: Vec<Shown>,
    /// UTC hour starts (Unix seconds) where a retained legacy Grid generation or load/storage interval prevents confirmed energy totals. Raw values are only in Data.
    unverified_hours: Option<Vec<i64>>,
    /// How the reads of consumption are doing.
    consumption_status: Status,
    /// `load`, and what storage took in per type, which `load` leaves out.
    /// Positive numbers.
    consumption: Vec<Shown>,
    /// How the reads of settled production are doing. In a zone without
    /// settlement it can be `ok` or `unavailable`, and `settled` is empty.
    settled_status: Status,
    /// Settled net production per type and complete day, at most 10 days back.
    /// It trails by days. Empty where there is no settlement.
    settled: Vec<Day>,
    /// Who is to be credited for the values in the answer. The same can occur
    /// more than once.
    sources: Vec<Credit>,
}
/// Grid frequency at a moment.
#[derive(Clone, Copy, Serialize)]
#[cfg_attr(test, derive(utoipa::ToSchema))]
#[cfg_attr(test, schema(as = FrequencySample))]
struct Sample {
    /// When it was measured.
    at: DateTime<Utc>,
    /// Frequency in Hz; 50 is nominal.
    hz: f64,
}
/// Grid frequency of one synchronous area.
#[derive(Serialize)]
#[cfg_attr(test, derive(utoipa::ToSchema))]
#[cfg_attr(test, schema(as = FrequencyArea))]
struct Area {
    /// Synchronous area: `NSA` the Nordic one, `CESA` Continental Europe,
    /// `GBSA` Great Britain, `ISA` the island of Ireland.
    id: &'static str,
    /// What there is to show. `unavailable` when no sample is recent enough.
    status: Status,
    /// The newest of `samples`. Null when there are none.
    #[cfg_attr(test, schema(required = true))]
    latest: Option<Sample>,
    /// At most one sample per 10 seconds from the last 45 minutes, oldest
    /// first.
    samples: Vec<Sample>,
}
/// Grid frequency of the synchronous areas.
#[derive(Serialize)]
#[cfg_attr(test, derive(utoipa::ToSchema))]
pub(super) struct Frequency {
    #[cfg_attr(test, schema(schema_with = super::api::private_live_frequency))]
    mode: &'static str,
    /// When the answer was put together.
    generated_at: DateTime<Utc>,
    /// When to ask again, in milliseconds from now.
    next_change_ms: i64,
    /// Always the same four areas, also those without samples.
    areas: Vec<Area>,
    /// Who is to be credited for the values in the answer, each once.
    sources: Vec<Credit>,
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(utoipa::IntoParams))]
#[cfg_attr(test, into_params(parameter_in = Query))]
struct Selection {
    /// Zone name as in `/api/v1/zones`.
    zone: String,
    /// Gives what is stored of the last seven days, for the time slider,
    /// instead of the last 30 hours, or 60 in zones that report late.
    #[serde(default)]
    timeline: bool,
}

/// Get a zone's production and consumption
///
/// Average power per type for the last 30 hours, or 60 in zones that report
/// late, and settled production per day. Returns stored values immediately;
/// due reads refresh independently, including while no page is open if
/// background collection is enabled. A cold eligible source is pending;
/// failed reads keep earlier values. `next_change_ms` is a bounded polling delay.
#[cfg_attr(test, utoipa::path(
    get,
    path = "/api/v1/live/production",
    operation_id = "getProduction",
    params(Selection),
    responses(
        (status = 200, description = "Successful response", body = Production, content_type = "application/json", headers(("Cache-Control" = String, description = "no-store"))),
        crate::error::responses::Denied,
        crate::error::responses::Invalid,
        crate::error::responses::UnknownZone,
        crate::error::responses::Internal,
        crate::error::responses::Database,
    )
))]
async fn production(
    _: Local,
    State(service): State<Arc<Power>>,
    Query(selection): Query<Selection>,
) -> Result<Response, ApiError> {
    let id = selection.zone;
    let Some(entity) = grid_entity(&id) else {
        return Err(ApiError::ZONE);
    };
    let cached = service
        .production(id, entity.clone(), selection.timeline)
        .await?;
    if cached.next_change_ms <= REFRESH_POLL.num_milliseconds() {
        service.schedule_refresh(entity);
    }
    Ok(uncached(cached))
}

/// Get the grid frequency
///
/// The last 45 minutes in four synchronous areas. Rolling unattended reads
/// share the cache with on-demand refreshes (at most once a minute).
#[cfg_attr(test, utoipa::path(
    get,
    path = "/api/v1/live/frequency",
    operation_id = "getFrequency",
    responses(
        (status = 200, description = "Successful response", body = Frequency, content_type = "application/json", headers(("Cache-Control" = String, description = "no-store"))),
        crate::error::responses::Denied,
        crate::error::responses::Internal,
    )
))]
async fn frequency(_: Local, State(service): State<Arc<Power>>) -> Result<Response, ApiError> {
    let read = tokio::spawn(async move { service.frequency().await });
    Ok(uncached(read.await?))
}

pub(super) fn router(service: impl Into<Arc<Power>>) -> Router {
    Router::new()
        .route("/api/v1/live/production", get(production))
        .route("/api/v1/live/frequency", get(frequency))
        .with_state(service.into())
}

#[cfg(test)]
pub(super) fn openapi() -> utoipa::openapi::OpenApi {
    #[derive(utoipa::OpenApi)]
    #[openapi(paths(production, frequency))]
    struct Api;
    <Api as utoipa::OpenApi>::openapi()
}

#[cfg(test)]
mod tests {
    use super::super::origins::{
        DANISH_CLASSES, DANISH_GENERATION, GENERATION, REALISED_LOAD, SETTLED,
    };
    use super::*;
    use axum::http::{StatusCode, header};
    use axum::{body::Body, http::Request};
    use serde_json::{Value as Json_, json};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use tower::ServiceExt;

    /// Invented values only.
    fn fake(calls: Arc<AtomicUsize>) -> (Fetch, Post) {
        let counted = calls.clone();
        let fetch: Fetch = Arc::new(move |url: reqwest::Url| {
            counted.fetch_add(1, Ordering::SeqCst);
            let path: Vec<&str> = url.path().split('/').collect();
            let entity = path[4].to_owned();
            let body = if matches!(entity.as_str(), "DK-DK1" | "DK-DK2") {
                let mut names: Vec<_> = DANISH_CLASSES.iter().map(|name| json!({"name":format!("{DANISH_GENERATION}{name}"),"provider":"energinet"})).collect();
                names.push(json!({"name":format!("{GENERATION}solar"),"provider":"entsoe"}));
                names
                    .push(json!({"name":format!("{REALISED_LOAD}total_load"),"provider":"entsoe"}));
                json!({"id":entity,"timeseries":names})
            } else if path.len() == 6 {
                json!({"id":entity,"timeseries":[
                    {"name":format!("{GENERATION}nuclear"),"provider":"entsoe"},
                    {"name":format!("{GENERATION}solar"),"provider":"entsoe"},
                    {"name":format!("{REALISED_LOAD}total_load"),"provider":"entsoe"},
                    {"name":format!("{REALISED_LOAD}consumption_estimate"),"provider":"entsoe"},
                    {"name":format!("{SETTLED}hydro"),"provider":"esett"},
                    {"name":"price.other","provider":"entsoe"},
                ]})
            } else {
                let provider = url.query_pairs().find(|(k, _)| k == "provider").unwrap().1;
                // Two samples in one step and one in the next.
                let base = (Utc::now().timestamp() - 60).div_euclid(10) * 10;
                let points: Vec<Json_> = [(0, 49.9), (1, 50.0), (10, 50.1)]
                    .iter()
                    .map(|(s, hz)| {
                        let at = DateTime::from_timestamp(base + s, 0).unwrap();
                        json!({"valid_time":iso(at),"value":hz})
                    })
                    .collect();
                json!({"entity":entity,"name":FREQUENCY,"provider":provider,"unit":"Hz",
                    "resolution":"PT1S","points":points})
            };
            Box::pin(async move { Some(serde_json::to_vec(&body).unwrap()) })
        });
        let post: Post = Arc::new(move |_, request: Vec<u8>| {
            calls.fetch_add(1, Ordering::SeqCst);
            let request: Json_ = serde_json::from_slice(&request).unwrap();
            let start: DateTime<Utc> = serde_json::from_value(request["start"].clone()).unwrap();
            let end: DateTime<Utc> = serde_json::from_value(request["end"].clone()).unwrap();
            let series: Vec<Json_> = request["series"]
                .as_array()
                .unwrap()
                .iter()
                .map(|asked| {
                    let mut series = asked.clone();
                    let name = asked["name"].as_str().unwrap();
                    if name.starts_with(DANISH_GENERATION) {
                        series["unit"] = "MW".into();
                        series["resolution"] = "PT5M".into();
                        series["points"] = (0..13).filter(|i| *i != 12 || !name.ends_with("solar"))
                            .map(|i| json!({"valid_time":iso(start + Duration::minutes(60 + i*5)), "value":10.0})).collect();
                        return series;
                    }
                    // Solar has nothing in the window.
                    let hours = if name.ends_with("solar") {
                        0
                    } else {
                        (end - start).num_hours()
                    };
                    series["unit"] = "MW".into();
                    series["resolution"] = "PT1H".into();
                    series["points"] = (0..hours)
                        .map(
                            |h| json!({"valid_time":iso(start + Duration::hours(h)),"value":100.0}),
                        )
                        .collect();
                    series
                })
                .collect();
            let body = json!({"series":series,"next":null});
            Box::pin(async move { Some(serde_json::to_vec(&body).unwrap()) })
        });
        (fetch, post)
    }

    async fn app(calls: Arc<AtomicUsize>) -> Router {
        let (fetch, post) = fake(calls);
        router(Power::new(
            fetch,
            post,
            Store::in_memory().await.unwrap(),
            false,
        ))
    }

    async fn request(app: &Router, path: &str, host: &str) -> (StatusCode, Json_) {
        let request = Request::get(path)
            .header(header::HOST, host)
            .body(Body::empty())
            .unwrap();
        let response = app.clone().oneshot(request).await.unwrap();
        let status = response.status();
        let bytes = axum::body::to_bytes(response.into_body(), 1 << 21)
            .await
            .unwrap();
        (status, serde_json::from_slice(&bytes).unwrap_or_default())
    }

    async fn ready_request(app: &Router, path: &str) -> (StatusCode, Json_) {
        tokio::time::timeout(std::time::Duration::from_secs(3), async {
            loop {
                let result = request(app, path, "localhost").await;
                if result.1["next_change_ms"]
                    .as_i64()
                    .is_some_and(|delay| delay > REFRESH_POLL.num_milliseconds())
                {
                    return result;
                }
                tokio::time::sleep(std::time::Duration::from_millis(5)).await;
            }
        })
        .await
        .expect("invented sources must finish")
    }

    const SE3: &str = "/api/v1/live/production?zone=SE3";

    #[tokio::test]
    async fn background_power_is_persisted_for_a_non_swedish_zone_without_a_page() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("power.sqlite");
        let calls = Arc::new(AtomicUsize::new(0));
        let origin = origins("FR")
            .iter()
            .find(|o| o.kind == Kind::Consumption)
            .unwrap();
        let generation = origins("FR")
            .iter()
            .find(|o| o.kind == Kind::Generation)
            .unwrap();
        let defer = AtomicBool::new(false);
        let run = |store: Store| {
            let (fetch, post) = fake(calls.clone());
            let owner = Power::new(fetch.clone(), post.clone(), store, false);
            owner.background_reader(fetch, post, false)
        };
        {
            let reader = run(Store::open(&db).await.unwrap());
            assert!(
                reader
                    .background_origin("FR", "FR", origin, &defer)
                    .await
                    .unwrap()
            );
            assert!(
                reader
                    .background_origin("FR", "FR", generation, &defer)
                    .await
                    .unwrap()
            );
            assert!(!defer.load(Ordering::Relaxed));
            let (from, to) = (Utc::now() - Duration::hours(31), Utc::now());
            for measure in [Measure::Load, Measure::Generation] {
                let found = reader
                    .store
                    .read(measure, &crate::store::Area::Zone("FR".into()), from, to)
                    .await
                    .unwrap();
                assert!(found.iter().any(|series| series.source == "rebase-entsoe" && !series.values.is_empty()));
            }
        }
        let count = calls.load(Ordering::SeqCst);
        let reader = run(Store::open(&db).await.unwrap());
        assert!(
            !reader
                .background_origin("FR", "FR", origin, &defer)
                .await
                .unwrap()
        );
        assert_eq!(
            calls.load(Ordering::SeqCst),
            count,
            "restart respects persisted due time"
        );
    }

    #[tokio::test]
    async fn historical_power_does_not_change_live_fetch_status() {
        let store = Store::in_memory().await.unwrap();
        let calls = Arc::new(AtomicUsize::new(0));
        let (fetch, post) = fake(calls.clone());
        let owner = Power::new(fetch.clone(), post.clone(), store.clone(), false);
        let reader = owner.background_reader(fetch, post, false);
        let from: DateTime<Utc> = "2026-01-05T00:00:00Z".parse().unwrap();
        let range = super::super::backfill::Range {
            from,
            to: from + Duration::days(1),
        };
        let origin = origins("FR")
            .iter()
            .find(|o| o.kind == Kind::Consumption)
            .unwrap();
        let deferred = AtomicBool::new(false);
        assert!(
            reader
                .historical_origin("FR", "FR", origin, "backfill/test/power", range, &deferred)
                .await
                .unwrap()
        );
        assert!(store.fetched(&origin.job("FR")).await.unwrap().is_none());
        let mark = store.fetched("backfill/test/power").await.unwrap().unwrap();
        assert_eq!(mark.covered, Some((range.from, range.to)));
        let found = store
            .read(Measure::Load, &origin.area("FR"), range.from, range.to)
            .await
            .unwrap();
        assert_eq!(found[0].values.len(), 24);
        assert_eq!(found[0].values[0].start, from);
        assert_eq!(found[0].source, origin.source);
    }

    #[tokio::test]
    async fn a_later_background_batch_failure_retains_the_earlier_fuels() {
        let store = Store::in_memory().await.unwrap();
        let calls = Arc::new(AtomicUsize::new(0));
        let (fetch, _) = fake(calls.clone());
        let counter = Arc::new(AtomicUsize::new(0));
        let post: Post = {
            let count = counter.clone();
            Arc::new(move |_, body| {
                let first = count.fetch_add(1, Ordering::SeqCst) == 0;
                let query: Json_ = serde_json::from_slice(&body).unwrap();
                Box::pin(async move {
                    if !first {
                        return None;
                    }
                    let mut series = query["series"][0].clone();
                    series["unit"] = "MW".into();
                    series["resolution"] = "PT1H".into();
                    series["points"] = json!([{"valid_time":query["start"],"value":42}]);
                    Some(serde_json::to_vec(&json!({"series":[series],"next":null})).unwrap())
                })
            })
        };
        let owner = Power::new(fetch.clone(), post.clone(), store.clone(), false);
        let mut reader = owner.background_reader(fetch, post, false);
        reader.batch_limit = 1;
        let origin = origins("FR")
            .iter()
            .find(|o| o.kind == Kind::Generation)
            .unwrap();
        let deferred = AtomicBool::new(false);
        assert!(
            reader
                .background_origin("FR", "FR", origin, &deferred)
                .await
                .unwrap()
        );
        assert_eq!(counter.load(Ordering::SeqCst), 2);
        let saved = store.fetched(&origin.job("FR")).await.unwrap().unwrap();
        assert!(
            saved.failed && saved.succeeded.is_some(),
            "partial read, not a complete success"
        );
        let found = store
            .read(
                Measure::Generation,
                &origin.area("FR"),
                Utc::now() - Duration::hours(31),
                Utc::now(),
            )
            .await
            .unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(
            (&found[0].variant, found[0].values[0].value),
            (&"nuclear".to_owned(), 42.)
        );
    }

    #[tokio::test]
    async fn interactive_interest_and_offline_cancel_background_without_marking_failure() {
        let store = Store::in_memory().await.unwrap();
        let origin = origins("FR")
            .iter()
            .find(|o| o.kind == Kind::Consumption)
            .unwrap();
        let started = Arc::new(tokio::sync::Notify::new());
        let observer = started.clone();
        let fetch: Fetch = Arc::new(move |_| {
            let started = observer.clone();
            Box::pin(async move {
                started.notify_one();
                std::future::pending().await
            })
        });
        let owner = Power::new(
            fetch.clone(),
            super::super::net::no_post(),
            store.clone(),
            false,
        );
        let reader = owner.background_reader(fetch.clone(), super::super::net::no_post(), true);
        let defer = AtomicBool::new(false);
        let task = reader.background_origin("FR", "FR", origin, &defer);
        tokio::pin!(task);
        tokio::select! {
            _ = started.notified() => {},
            _ = &mut task => panic!("read must wait for the invented source"),
        }
        let guard = owner.foreground();
        assert!(!task.await.unwrap());
        assert!(defer.load(Ordering::Relaxed));
        assert!(store.fetched(&origin.job("FR")).await.unwrap().is_none());
        drop(guard);

        let offline = Power::new(
            fetch,
            super::super::net::no_post(),
            store.clone().only_read(),
            false,
        );
        assert!(
            !offline
                .background_origin("FR", "FR", origin, &defer)
                .await
                .unwrap()
        );
        assert!(store.fetched(&origin.job("FR")).await.unwrap().is_none());
    }

    #[tokio::test]
    async fn deferred_or_failed_background_reads_do_not_destroy_existing_intervals() {
        let store = Store::in_memory().await.unwrap();
        let origin = origins("FR")
            .iter()
            .find(|o| o.kind == Kind::Consumption)
            .unwrap();
        let old = DateTime::from_timestamp(Utc::now().timestamp(), 0).unwrap() - Duration::hours(2);
        let val = Value::new(old - Duration::hours(1), old, 42.);
        let key = Key {
            measure: Measure::Load,
            area: origin.area("FR"),
            variant: String::new(),
            source: origin.source,
            unit: "MW",
        };
        store
            .save(Answer::new(&origin.job("FR"), vec![(key, vec![val])]), old)
            .await;
        let deferred = Arc::new(AtomicBool::new(false));
        let noted = deferred.clone();
        let refused: Fetch = Arc::new(move |_| {
            let noted = noted.clone();
            Box::pin(async move {
                noted.store(true, Ordering::Relaxed);
                None
            })
        });
        let reader = Power::new(refused, super::super::net::no_post(), store.clone(), false);
        assert!(
            !reader
                .background_origin("FR", "FR", origin, &deferred)
                .await
                .unwrap()
        );
        assert!(
            !store
                .fetched(&origin.job("FR"))
                .await
                .unwrap()
                .unwrap()
                .failed
        );

        let failing = Power::new(
            super::super::net::no_fetch(),
            super::super::net::no_post(),
            store.clone(),
            false,
        );
        assert!(
            failing
                .background_origin("FR", "FR", origin, &deferred)
                .await
                .unwrap()
        );
        assert!(
            store
                .fetched(&origin.job("FR"))
                .await
                .unwrap()
                .unwrap()
                .failed
        );
        assert!(
            !failing
                .background_origin("FR", "FR", origin, &deferred)
                .await
                .unwrap(),
            "background backs off after a real failure"
        );
        let found = store
            .read(
                Measure::Load,
                &origin.area("FR"),
                old - Duration::hours(2),
                old,
            )
            .await
            .unwrap();
        assert_eq!(found[0].values, vec![val]);
    }

    #[tokio::test]
    async fn cold_and_warm_requests_do_not_wait_for_a_hanging_provider_or_zone_lock() {
        use tokio::sync::Notify;
        let store = Store::in_memory().await.unwrap();
        let calls = Arc::new(AtomicUsize::new(0));
        let hanging = Arc::new(AtomicBool::new(false));
        let started = Arc::new(Notify::new());
        let gate = Arc::new(Notify::new());
        let b_started = Arc::new(Notify::new());
        let b_gate = Arc::new(Notify::new());
        let (fetch, post) = fake(calls.clone());
        let counted = calls.clone();
        let (flag, entered, release) = (hanging.clone(), started.clone(), gate.clone());
        let (b_entered, b_release) = (b_started.clone(), b_gate.clone());
        let fetch: Fetch = Arc::new(move |url| {
            let (b_entered, b_release) = (b_entered.clone(), b_release.clone());
            let (flag, entered, release, counted, fetch) = (
                flag.clone(),
                entered.clone(),
                release.clone(),
                counted.clone(),
                fetch.clone(),
            );
            Box::pin(async move {
                let entity = url.path().split('/').nth(4).unwrap_or_default();
                if entity == "FR" {
                    b_entered.notify_one();
                    b_release.notified().await;
                }
                if entity == "SE-SE3" && flag.load(Ordering::SeqCst) {
                    counted.fetch_add(1, Ordering::SeqCst);
                    entered.notify_one();
                    release.notified().await;
                    return None;
                }
                fetch(url).await
            })
        });
        let power = Arc::new(Power::new(fetch, post, store.clone(), false));
        let app = router(power.clone());
        let fast = async |path| {
            tokio::time::timeout(
                std::time::Duration::from_secs(1),
                request(&app, path, "localhost"),
            )
            .await
            .expect("HTTP reads must not wait for a provider")
        };
        hanging.store(true, Ordering::SeqCst);
        let (code, cold) = fast(SE3).await;
        assert_eq!(code, StatusCode::OK);
        assert_eq!(cold["generation_status"], "pending");
        assert_eq!(cold["generation"], json!([]));
        assert_eq!(cold["next_change_ms"], REFRESH_POLL.num_milliseconds());
        started.notified().await;
        for path in [SE3, SE3, "/api/v1/live/production?zone=FR"] {
            assert_eq!(fast(path).await.1["generation_status"], "pending");
        }
        assert_eq!(
            calls.load(Ordering::SeqCst),
            1,
            "one bounded target and no duplicate in-flight read"
        );
        // The unattended worker may make useful progress while A is hung.
        let origin = origins("BE")
            .iter()
            .find(|o| o.kind == Kind::Generation)
            .unwrap();
        let deferred = AtomicBool::new(false);
        assert!(
            tokio::time::timeout(
                std::time::Duration::from_secs(1),
                power.background_origin("BE", "BE", origin, &deferred)
            )
            .await
            .unwrap()
            .unwrap()
        );
        assert!(!deferred.load(Ordering::SeqCst));
        // B is already queued. Releasing A's failed first origin must give B
        // the next turn, not continue A's remaining origins or duplicate A.
        let release_time = Utc::now();
        hanging.store(false, Ordering::SeqCst);
        gate.notify_one();
        tokio::time::timeout(std::time::Duration::from_secs(1), b_started.notified())
            .await
            .unwrap();
        let a_gen = origins("SE3")
            .iter()
            .find(|o| o.kind == Kind::Generation)
            .unwrap();
        let a_load = origins("SE3")
            .iter()
            .find(|o| o.kind == Kind::Consumption)
            .unwrap();
        let failed = store.fetched(&a_gen.job("SE3")).await.unwrap().unwrap();
        assert!(failed.failed && failed.attempted >= release_time - Duration::seconds(1));
        assert!(
            failed.left(Utc::now(), PRODUCTION_TTL, PRODUCTION_RETRY)
                > PRODUCTION_RETRY - Duration::seconds(2)
        );
        assert!(
            store.fetched(&a_load.job("SE3")).await.unwrap().is_none(),
            "B gets the next turn before A's remaining origins"
        );
        for _ in 0..4 {
            assert_eq!(fast(SE3).await.0, StatusCode::OK);
        }
        b_gate.notify_one();
        // Wait for the fair worker to drain both coalesced visits.
        tokio::time::timeout(std::time::Duration::from_secs(3), async {
            while power.selected.lock().unwrap().running {
                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            }
        })
        .await
        .unwrap();
        let b_gen = origins("FR")
            .iter()
            .find(|o| o.kind == Kind::Generation)
            .unwrap();
        assert!(
            store
                .fetched(&b_gen.job("FR"))
                .await
                .unwrap()
                .unwrap()
                .succeeded
                .is_some()
        );
        // Force a due refresh, then prime a known cached frame.
        store.age(PRODUCTION_RETRY).await;
        power.refresh("SE-SE3", Utc::now()).await.unwrap();
        let (_, warm) = fast(SE3).await;
        assert!(!warm["generation"].as_array().unwrap().is_empty());
        assert!(!warm["settled"].as_array().unwrap().is_empty());
        store.age(PRODUCTION_TTL).await;
        hanging.store(true, Ordering::SeqCst);
        let (_, due) = fast(SE3).await;
        assert_eq!(due["generation"], warm["generation"]);
        started.notified().await;
        let (_, in_flight) = fast(SE3).await;
        assert_eq!(in_flight["generation"], warm["generation"]);
        assert_eq!(in_flight["settled"], warm["settled"]);
        assert_eq!(in_flight["next_change_ms"], REFRESH_POLL.num_milliseconds());
        // Same-zone provider remains hung and holds its network lock; read-only
        // response must still return rows. Runtime drops the artificial task.
    }

    #[tokio::test]
    async fn a_long_selected_visit_does_not_repeat_an_earlier_origin() {
        let store = Store::in_memory().await.unwrap();
        let (fetch, post) = fake(Arc::default());
        let power = Power::new(fetch, post, store.clone(), false);
        let mut job = SelectedJob {
            entity: "SE-SE3".into(),
            listed: Listings::new(),
            next_origin: 0,
            next_part: 0,
        };
        let origin = origins("SE3");
        assert!(power.selected_turn(&mut job).await.unwrap());
        assert!(
            store
                .fetched(&origin[0].job("SE3"))
                .await
                .unwrap()
                .is_some()
        );
        // Simulate waiting behind many other zones, longer than the TTL.
        store.age(PRODUCTION_TTL).await;
        assert!(power.selected_turn(&mut job).await.unwrap());
        assert!(
            store
                .fetched(&origin[1].job("SE3"))
                .await
                .unwrap()
                .is_some()
        );
        store.age(PRODUCTION_TTL).await;
        assert!(power.selected_turn(&mut job).await.unwrap());
        assert!(
            store
                .fetched(&origin[2].job("SE3"))
                .await
                .unwrap()
                .is_some()
        );
        assert!(!power.selected_turn(&mut job).await.unwrap());
    }

    #[tokio::test]
    async fn unattended_swedish_settlement_is_available_before_any_request() {
        let store = Store::in_memory().await.unwrap();
        let calls = Arc::new(AtomicUsize::new(0));
        let (fetch, post) = fake(calls.clone());
        let service = Power::new(fetch, post, store.clone(), false);
        let settled = origins("SE3")
            .iter()
            .find(|o| o.kind == Kind::Settled)
            .unwrap();
        let deferred = AtomicBool::new(false);
        assert!(
            service
                .background_origin("SE-SE3", "SE3", settled, &deferred)
                .await
                .unwrap()
        );
        let previous_calls = calls.load(Ordering::SeqCst);
        assert!(
            !service
                .background_origin("FR", "FR", settled, &deferred)
                .await
                .unwrap()
        );
        let cached = service
            .production("SE3".into(), "SE-SE3".into(), false)
            .await
            .unwrap();
        assert_eq!(cached.settled.len(), SETTLED_DAYS as usize);
        assert_eq!(cached.settled_status, Status::Ok);
        assert_eq!(calls.load(Ordering::SeqCst), previous_calls);
    }

    #[tokio::test]
    async fn cached_rows_from_another_approved_job_are_visible_without_a_provider() {
        let store = Store::in_memory().await.unwrap();
        let origin = origins("FR")
            .iter()
            .find(|o| o.kind == Kind::Generation)
            .unwrap();
        let end = DateTime::from_timestamp(Utc::now().timestamp() / 3600 * 3600, 0).unwrap();
        let key = Key {
            measure: Measure::Generation,
            area: origin.area("FR"),
            variant: "nuclear".into(),
            source: origin.source,
            unit: "MW",
        };
        store
            .save(
                Answer::new(
                    "another-approved-job",
                    vec![(key, vec![Value::new(end - Duration::hours(1), end, 42.)])],
                ),
                end,
            )
            .await;
        let calls = Arc::new(AtomicUsize::new(0));
        let (fetch, post) = fake(calls.clone());
        let app = router(Power::new(fetch, post, store.only_read(), false));
        let (_, stored) = request(&app, "/api/v1/live/production?zone=FR", "localhost").await;
        assert_eq!(stored["generation"][0]["points"][0]["value"], 42.);
        assert_eq!(stored["generation_fetched_at"], Json_::Null);
        assert_eq!(calls.load(Ordering::SeqCst), 0);
    }

    #[tokio::test]
    async fn danish_zones_use_only_complete_energinet_samples_and_entsoe_load() {
        let app = app(Arc::default()).await;
        for zone in ["DK_1", "DK2"] {
            let (_, body) =
                ready_request(&app, &format!("/api/v1/live/production?zone={zone}")).await;
            assert_eq!(body["generation_name"], described("DK2").0);
            let series = body["generation"].as_array().unwrap();
            assert_eq!(series.len(), 5);
            assert!(
                series
                    .iter()
                    .all(|s| s["points"].as_array().unwrap().len() == 12)
            );
            assert_eq!(body["consumption"][0]["type"], "load");
        }
    }

    #[tokio::test]
    async fn production_is_read_once_per_zone_and_kept_apart_by_type() {
        let calls = Arc::new(AtomicUsize::new(0));
        let app = app(calls.clone()).await;
        let (status, body) = ready_request(&app, SE3).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["generation_status"], "ok");
        // A type without values is left out, not shown as zero.
        assert_eq!(body["generation"].as_array().unwrap().len(), 1);
        assert_eq!(body["generation"][0]["type"], "nuclear");
        assert_eq!(body["generation"][0]["points"][0]["value"], 100.0);
        let consumption = body["consumption"].as_array().unwrap();
        assert_eq!(consumption.len(), 1);
        assert_eq!(consumption[0]["type"], "load");
        assert_eq!(body["consumption_status"], "ok");
        let wait = body["next_change_ms"].as_i64().unwrap();
        let ttl = PRODUCTION_TTL.num_milliseconds();
        assert!((ttl - 5000..=ttl).contains(&wait), "{wait}");
        assert_eq!(body["settled"][0]["type"], "hydro");
        assert_eq!(
            body["settled"].as_array().unwrap().len(),
            SETTLED_DAYS as usize
        );
        assert_eq!(body["sources"].as_array().unwrap().len(), 3);
        assert_eq!(calls.load(Ordering::SeqCst), 4);
        request(&app, SE3, "localhost").await;
        assert_eq!(calls.load(Ordering::SeqCst), 4);
    }

    #[tokio::test]
    async fn zones_that_report_the_day_after_are_read_further_back() {
        let app = app(Arc::default()).await;
        for (zone, hours) in [("AL", 60), ("MK", 60), ("SE3", 30)] {
            let path = format!("/api/v1/live/production?zone={zone}");
            let (_, body) = ready_request(&app, &path).await;
            for kind in ["generation", "consumption"] {
                let points = body[kind][0]["points"].as_array().unwrap();
                // The first can begin just before the hours that are shown.
                assert!((hours - 1..=hours).contains(&points.len()), "{zone} {kind}");
            }
        }
    }

    /// Entity, provider, name, unit, the value of each of five hours, and how many
    /// hours ago the last began.
    type Told = (
        &'static str,
        &'static str,
        &'static str,
        &'static str,
        f64,
        i64,
    );

    /// Answers as a Grid API with these series.
    fn grid_with(series: &'static [Told]) -> (Fetch, Post) {
        let fetch: Fetch = Arc::new(move |url: reqwest::Url| {
            let entity = url.path().split('/').nth(4).unwrap().to_owned();
            let own = series.iter().filter(|s| s.0 == entity);
            let names: Vec<_> = own.map(|s| json!({"provider": s.1, "name": s.2})).collect();
            let body = json!({"id": entity, "timeseries": names});
            Box::pin(async move { Some(serde_json::to_vec(&body).unwrap()) })
        });
        let post: Post = Arc::new(move |_, request: Vec<u8>| {
            let request: Json_ = serde_json::from_slice(&request).unwrap();
            let hour = DateTime::from_timestamp(Utc::now().timestamp() / 3600 * 3600, 0).unwrap();
            let all = request["series"].as_array().unwrap().iter().map(|asked| {
                let is = |key: &str, value: &str| asked[key] == value;
                let own = |s: &&_| {
                    let s: &Told = s;
                    is("entity", s.0) && is("provider", s.1) && is("name", s.2)
                };
                let &(.., unit, value, ago) = series.iter().find(own).unwrap();
                let at = |h| iso(hour - Duration::hours(h));
                let points = (ago..ago + 5).rev();
                let points = points.map(|h| json!({"valid_time": at(h), "value": value}));
                let mut answer = asked.clone();
                answer["unit"] = unit.into();
                answer["resolution"] = "PT1H".into();
                answer["points"] = points.collect();
                answer
            });
            let body = json!({"series": all.collect::<Vec<_>>(), "next": null});
            Box::pin(async move { Some(serde_json::to_vec(&body).unwrap()) })
        });
        (fetch, post)
    }

    const LOAD: &str = "consumption.realised_load.total_load";
    const STORED: &str = "consumption.realised_load.pumped_storage_pumping_load";
    const ONSHORE: &str = "production.realised_output.actual_generation_per_type.wind_onshore";
    const HYDRO: &str =
        "production.realised_output.actual_generation_per_type.hydro_run_of_river_and_poundage";
    const NUCLEAR: &str = "production.realised_output.actual_generation_per_type.nuclear";

    async fn body_of(answers: (Fetch, Post), zone: &str) -> Production {
        let store = Store::in_memory().await.unwrap();
        let power = Power::new(answers.0, answers.1, store, false);
        let entity = grid_entity(zone).unwrap();
        power.refresh(&entity, Utc::now()).await.unwrap();
        power.production(zone.into(), entity, false).await.unwrap()
    }
    /// Type, value, number of values and who is missing.
    fn brief(all: &[Shown]) -> Vec<(&str, f64, usize, Vec<&str>)> {
        let of = |s: &'_ Shown| {
            let rest = s.partial.clone()?;
            let first = s.points.iter().position(|p| p.start == rest.from)?;
            let points = &s.points[first..];
            Some((points[0].value, points.len(), rest.missing))
        };
        let all = all.iter().filter_map(|s| Some((s.kind.as_str(), of(s)?)));
        all.map(|(kind, (value, count, missing))| (kind, value, count, missing))
            .collect()
    }

    #[tokio::test]
    async fn dutch_hours_after_ned_are_from_entsoe_and_said_to_lack_small_plants() {
        let body = body_of(
            grid_with(&[
                ("NL", "ned", ONSHORE, "kWh", 4_000_000.0, 3),
                ("NL", "ned", NUCLEAR, "kWh", 500_000.0, 3),
                ("NL", "ned", LOAD, "kWh", 9_000_000.0, 3),
                ("NL", "entsoe", ONSHORE, "MW", 900.0, 1),
                ("NL", "entsoe", NUCLEAR, "MW", 501.0, 1),
                // NED has no such type, but all of the country.
                ("NL", "entsoe", HYDRO, "MW", 40.0, 1),
                ("NL", "entsoe", LOAD, "MW", 7000.0, 1),
            ]),
            "NL",
        )
        .await;
        assert_eq!(
            (body.generation_name, body.generation_status),
            (described("NL").0, Status::Ok)
        );
        let onshore = body.generation.iter().find(|s| s.kind == "wind_onshore");
        assert_eq!(onshore.unwrap().points[0].value, 4000.0);
        assert_eq!(
            brief(&body.generation),
            [
                ("nuclear", 501.0, 2, vec![]),
                ("wind_onshore", 900.0, 2, vec!["most small plants"]),
            ]
        );
        assert_eq!(body.consumption[0].points[0].value, 9000.0);
        assert_eq!(brief(&body.consumption)[0].1, 7000.0);
        assert_eq!(body.sources.len(), 4);
    }

    #[tokio::test]
    async fn without_ned_all_dutch_hours_are_from_entsoe() {
        let body = body_of(
            grid_with(&[
                ("NL", "entsoe", ONSHORE, "MW", 900.0, 1),
                ("NL", "entsoe", LOAD, "MW", 7000.0, 1),
            ]),
            "NL",
        )
        .await;
        assert_eq!(
            brief(&body.generation),
            [("wind_onshore", 900.0, 5, vec!["most small plants"])]
        );
        assert_eq!(brief(&body.consumption)[0].2, 5);
    }

    #[test]
    fn a_failed_source_that_is_still_used_makes_the_state_stale() {
        let now = Utc::now();
        let found = |hours: i64, failed| {
            let start = now - Duration::hours(hours);
            Dataset {
                data: vec![TypeSeries {
                    kind: "nuclear".into(),
                    points: vec![Value::new(start, start + Duration::hours(1), 1.0)],
                }],
                read: Some(Fetched {
                    attempted: now,
                    succeeded: Some(start),
                    failed,
                    covered: None,
                }),
                unverified_hours: Default::default(),
            }
        };
        let [own, .., after, _] = origins("NL") else {
            panic!("four")
        };
        for (hours, used, status) in [(2, true, Status::Stale), (9, false, Status::Ok)] {
            let mut part = Part::default();
            part.add(own, found(8, false));
            assert_eq!(part.add(after, found(hours, true)), used);
            assert_eq!(Fetched::status(part.read), status);
        }
    }

    #[tokio::test]
    async fn turkish_solar_is_said_to_lack_unlicensed_plants() {
        const SOLAR: &str = "production.realised_output.actual_generation_per_type.solar";
        const RIVER: &str = "production.realised_output.actual_generation_per_type.river";
        let body = body_of(
            grid_with(&[
                ("TR", "epias", SOLAR, "MWh", 50.0, 1),
                ("TR", "epias", RIVER, "MWh", 60.0, 1),
                ("TR", "epias", LOAD, "MWh", 130.0, 1),
            ]),
            "TR",
        )
        .await;
        assert_eq!(body.generation[0].kind, "hydro_run_of_river_and_poundage");
        assert_eq!(
            brief(&body.generation),
            [("solar", 50.0, 5, vec!["unlicensed plants"])]
        );
        assert_eq!(body.consumption[0].points[0].value, 130.0);
    }

    #[tokio::test]
    async fn irish_consumption_is_of_both_parts_or_said_to_lack_one() {
        const REPUBLIC: Told = ("IE", "entsoe", LOAD, "MW", 4000.0, 1);
        const SOUTH: Told = ("IE", "smartgriddashboard", LOAD, "MW", 4100.0, 1);
        const NORTH: Told = ("GB-NIR", "smartgriddashboard", LOAD, "MW", 700.0, 1);
        let body = body_of(grid_with(&[REPUBLIC, SOUTH, NORTH]), "IE_SEM").await;
        assert_eq!(body.consumption[0].points[0].value, 4800.0);
        assert!(brief(&body.consumption).is_empty());

        // Also beside what storage takes in, which is for the whole island.
        const PUMPING: Told = ("SEM", "entsoe", STORED, "MW", 90.0, 1);
        let body = body_of(grid_with(&[REPUBLIC, PUMPING]), "IE_SEM").await;
        assert_eq!(body.consumption.len(), 2);
        assert_eq!(body.consumption[0].kind, "hydro_pumped_storage");
        assert_eq!(
            brief(&body.consumption),
            [("load", 4000.0, 5, vec!["Northern Ireland"])]
        );
        assert_eq!(body.consumption_status, Status::Ok);
    }

    #[tokio::test]
    async fn britain_has_production_and_consumption_from_elexon() {
        let fetch: Fetch = Arc::new(|url| {
            let body = gb::fake(&url);
            Box::pin(async move { body })
        });
        let post: Post = Arc::new(|_, _| Box::pin(async { None }));
        let body = body_of((fetch, post), "GB").await;
        assert_eq!(body.generation[0].kind, "wind");
        assert_eq!(body.consumption[0].kind, "load");
        assert_eq!(body.sources.len(), 2);
    }

    #[tokio::test]
    async fn paged_grid_nulls_leave_history_and_backfill_incomplete() {
        let start = "2026-01-05T00:00:00Z".parse::<DateTime<Utc>>().unwrap();
        let end = start + Duration::hours(1);
        let post: Post =
            Arc::new(move |_, request| {
                let query: Json_ = serde_json::from_slice(&request).unwrap();
                let second = query.get("cursor").is_some();
                let mut answer = query["series"][0].clone();
                answer["unit"] = json!("MW");
                answer["resolution"] = json!("PT15M");
                // Include the null boundary on both pages; it is one slot, not a
                // measurement. The second page has another explicit null.
                let rows = if second {
                    vec![(15, None), (30, Some(200.0)), (45, None)]
                } else {
                    vec![(0, Some(100.0)), (15, None)]
                };
                answer["points"] =
                    json!(rows.into_iter().map(|(minutes, value)| json!({
                "valid_time": iso(start + Duration::minutes(minutes)), "value":value,
            })).collect::<Vec<_>>());
                let next = if second { None } else { Some("second") };
                let body = json!({"series":[answer],"next":next});
                Box::pin(async move { Some(serde_json::to_vec(&body).unwrap()) })
            });
        let store = Store::in_memory().await.unwrap();
        let power = Power::new(super::super::net::no_fetch(), post, store.clone(), false);
        let origin = origins("SE3")
            .iter()
            .find(|o| o.kind == Kind::Generation)
            .unwrap();
        let name = format!("{GENERATION}nuclear");
        let read = power
            .many_batch("SE-SE3", origin, &[&name], start, end)
            .await
            .unwrap();
        let range = super::super::backfill::Range {
            from: start,
            to: end,
        };
        let job = "backfill/invented/partial-grid";
        super::super::backfill::save(&store, job, range, Some(power_series(origin, "SE3", read)))
            .await;
        let marker = store.fetched(job).await.unwrap().unwrap();
        assert!(marker.failed && marker.covered.is_none());

        // The user-facing history route must never see a complete nuclear hour.
        let history = super::super::history::router(store.clone());
        let (status, body) = request(
            &history,
            &format!("/api/v1/live/zone-history?zone=SE3&at={}", iso(end)),
            "localhost",
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        let hour = body["hours"].as_array().unwrap().last().unwrap();
        assert_eq!(hour["comparable"], false);
        assert!(
            hour["generation"]
                .as_array()
                .unwrap()
                .iter()
                .any(|r| r["type"] == "nuclear" && r["mw"].is_null())
        );

        // The explorer's actual coverage endpoint reports only measured time.
        let explorer = super::super::explorer::router(store);
        let (status, catalogue) = request(&explorer, "/api/v1/live/data", "localhost").await;
        assert_eq!(status, StatusCode::OK);
        let id = catalogue.as_array().unwrap()[0]["id"].as_i64().unwrap();
        let req = Request::post("/api/v1/live/data/chart")
            .header(header::HOST, "localhost")
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(
                json!({"ids":[id],"from":start.timestamp(),"to":end.timestamp()}).to_string(),
            ))
            .unwrap();
        let response = explorer.oneshot(req).await.unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let bytes = axum::body::to_bytes(response.into_body(), 1 << 20)
            .await
            .unwrap();
        let summary: Json_ = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(summary["covered"], 1800);
        assert_eq!(summary["count"], 2);
    }

    #[tokio::test]
    async fn sparse_quarters_are_not_promoted_to_measured_hours() {
        let (fetch, post) = fake(Arc::default());
        let post: Post = Arc::new(move |url, request| {
            let answer = post(url, request);
            Box::pin(async move {
                let mut body: Json_ = serde_json::from_slice(&answer.await?).ok()?;
                // Only the ambiguous ENTSO-E rows claim quarter-hour delivery.
                // Keep the settlement dataset's actual native hourly label.
                for series in body["series"].as_array_mut()? {
                    if series["provider"] == "entsoe" && series["resolution"] == "PT1H" {
                        series["resolution"] = json!("PT15M");
                    }
                }
                serde_json::to_vec(&body).ok()
            })
        });
        let power = Power::new(fetch, post, Store::in_memory().await.unwrap(), false);
        power.refresh("SE-SE3", Utc::now()).await.unwrap();
        let read = power.production("SE3".into(), "SE-SE3".into(), false).await;
        let body = read.unwrap();
        assert!(!body.generation.is_empty() && !body.consumption.is_empty());
        for series in body.generation.iter().chain(&body.consumption) {
            assert!(!series.points.is_empty());
            assert!(
                series
                    .points
                    .iter()
                    .all(|p| p.end - p.start == Duration::minutes(15))
            );
        }
        assert_eq!(body.settled.len(), SETTLED_DAYS as usize);
    }

    #[tokio::test]
    async fn stored_production_survives_a_restart() {
        let store = Store::in_memory().await.unwrap();
        let calls = Arc::new(AtomicUsize::new(0));
        let start = || {
            let (fetch, post) = fake(calls.clone());
            router(Power::new(fetch, post, store.clone(), false))
        };
        let (_, before) = ready_request(&start(), SE3).await;
        let (_, after) = request(&start(), SE3, "localhost").await;
        assert_eq!(before["generation"], after["generation"]);
        assert_eq!(before["consumption"], after["consumption"]);
        assert_eq!(calls.load(Ordering::SeqCst), 4);
    }

    #[tokio::test]
    async fn a_series_the_api_cannot_read_keeps_its_earlier_values() {
        let failing: Arc<std::sync::Mutex<&str>> = Arc::default();
        let (fetch, post) = fake(Arc::default());
        let switch = failing.clone();
        let post: Post = Arc::new(move |url, request| {
            let answer = post(url, request);
            let broken = *switch.lock().unwrap();
            Box::pin(async move {
                let mut body: Json_ = serde_json::from_slice(&answer.await?).ok()?;
                for series in body["series"].as_array_mut()? {
                    let name = series["name"].as_str()?;
                    if !broken.is_empty() && name.contains(broken) {
                        *series = json!({"entity":series["entity"],"name":name,
                            "provider":series["provider"],"error":{"code":"platform_unavailable"}});
                    }
                }
                serde_json::to_vec(&body).ok()
            })
        });
        let power = Power::new(fetch, post, Store::in_memory().await.unwrap(), false);
        let read = async || {
            power.refresh("SE-SE3", Utc::now()).await.unwrap();
            let read = power.production("SE3".into(), "SE-SE3".into(), false).await;
            read.unwrap()
        };
        assert_eq!(read().await.generation_status, Status::Ok);
        // Every series of a dataset failing, and then one of them.
        for broken in ["production.", "nuclear", "total_load"] {
            *failing.lock().unwrap() = broken;
            power.store.age(PRODUCTION_TTL).await;
            let body = read().await;
            let expected = match broken {
                "total_load" => (Status::Ok, Status::Stale),
                _ => (Status::Stale, Status::Ok),
            };
            let statuses = (body.generation_status, body.consumption_status);
            assert_eq!(statuses, expected, "{broken}");
            assert_eq!(body.generation[0].kind, "nuclear");
            assert_eq!(body.consumption[0].kind, "load");
            assert!(!body.settled.is_empty());
        }
    }

    #[tokio::test]
    async fn frequency_is_thinned_per_area() {
        let calls = Arc::new(AtomicUsize::new(0));
        let app = app(calls.clone()).await;
        let (_, body) = request(&app, "/api/v1/live/frequency", "127.0.0.1").await;
        assert_eq!(body["areas"][0]["id"], "NSA");
        assert_eq!(body["areas"][0]["samples"].as_array().unwrap().len(), 2);
        assert_eq!(body["areas"][0]["samples"][0]["hz"], 50.0);
        assert_eq!(body["areas"][0]["latest"]["hz"], 50.1);
        request(&app, "/api/v1/live/frequency", "127.0.0.1").await;
        assert_eq!(calls.load(Ordering::SeqCst), AREAS.len());
    }

    #[tokio::test]
    async fn live_frequency_read_retains_actual_latest_measurement_without_extra_fetch() {
        let calls = Arc::new(AtomicUsize::new(0));
        let (fetch, post) = fake(calls.clone());
        let store = Store::in_memory().await.unwrap();
        let service = Power::new(fetch, post, store.clone(), true);
        let result = service.frequency().await;
        let last = result.areas[0].latest.unwrap();
        assert_eq!(
            store
                .frequency_at("NSA", "rebase-svk", last.at)
                .await
                .unwrap(),
            Some((last.at, last.hz))
        );
        assert_eq!(calls.load(Ordering::SeqCst), AREAS.len());
    }

    #[tokio::test]
    async fn unattended_frequency_reuses_cache_and_resumes_with_real_samples() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("frequency.sqlite");
        let store = Store::open(&db).await.unwrap();
        let calls = Arc::new(AtomicUsize::new(0));
        let (fetch, post) = fake(calls.clone());
        let live = Power::new(fetch.clone(), post.clone(), store.clone(), true);
        let background = live.background_reader(fetch.clone(), post.clone(), true);
        let deferred = AtomicBool::new(false);
        assert!(
            background
                .background_frequency(0, true, &deferred)
                .await
                .unwrap()
        );
        let (area, _) = live.area(0, Utc::now()).await;
        let measured = area.latest.unwrap();
        assert_eq!(calls.load(Ordering::SeqCst), 1, "shared cache");
        let job = frequency_history::job("NSA", "rebase-svk");
        let attempt = store.fetched(&job).await.unwrap().unwrap();
        assert!(!attempt.failed && attempt.covered.is_none());
        assert_eq!(
            store
                .frequency_at("NSA", "rebase-svk", measured.at)
                .await
                .unwrap(),
            Some((measured.at, measured.hz))
        );
        // Missing minutes outside the returned samples remain unknown.
        assert!(
            store
                .frequency_at("NSA", "rebase-svk", measured.at - Duration::minutes(2))
                .await
                .unwrap()
                .is_none()
        );
        drop((live, background, store));
        let store = Store::open(&db).await.unwrap();
        let restarted = Power::new(fetch.clone(), post.clone(), store.clone(), true);
        assert!(
            !restarted
                .background_frequency(0, true, &deferred)
                .await
                .unwrap()
        );
        assert_eq!(
            calls.load(Ordering::SeqCst),
            1,
            "restart respects persisted pacing"
        );
        assert_eq!(
            store
                .frequency_at("NSA", "rebase-svk", measured.at)
                .await
                .unwrap(),
            Some((measured.at, measured.hz))
        );
        store.age(FREQUENCY_UNATTENDED_KEYED).await;
        assert!(
            restarted
                .background_frequency(0, true, &deferred)
                .await
                .unwrap()
        );
        assert_eq!(calls.load(Ordering::SeqCst), 2);
        // The older actual sample cannot be replaced by an earlier sample in
        // the overlapping minute, and restarts do not create synthetic rows.
        assert!(
            store
                .frequency_at("NSA", "rebase-svk", measured.at + Duration::minutes(2))
                .await
                .unwrap()
                .is_none()
        );
        let offline = Power::new(fetch, post, store.clone().only_read(), true);
        for index in 0..AREAS.len() {
            assert!(
                !offline
                    .background_frequency(index, true, &deferred)
                    .await
                    .unwrap()
            );
            assert!(offline.area(index, Utc::now()).await.0.samples.is_empty());
        }
        assert_eq!(
            calls.load(Ordering::SeqCst),
            2,
            "offline does not contact source"
        );
    }

    #[tokio::test]
    async fn unattended_frequency_failure_is_persisted_but_not_pacing_deferral() {
        let store = Store::in_memory().await.unwrap();
        let calls = Arc::new(AtomicUsize::new(0));
        let counted = calls.clone();
        let failing: Fetch = Arc::new(move |_| {
            counted.fetch_add(1, Ordering::SeqCst);
            Box::pin(async { None })
        });
        let deferred = Arc::new(AtomicBool::new(false));
        let reader = Power::new(
            failing.clone(),
            super::super::net::no_post(),
            store.clone(),
            false,
        );
        assert!(
            reader
                .background_frequency(1, false, &deferred)
                .await
                .unwrap()
        );
        let job = frequency_history::job("CESA", "rebase-mavir");
        let attempt = store.fetched(&job).await.unwrap().unwrap();
        assert!(attempt.failed && attempt.succeeded.is_none());
        let restarted = Power::new(failing, super::super::net::no_post(), store.clone(), false);
        assert!(
            !restarted
                .background_frequency(1, false, &deferred)
                .await
                .unwrap()
        );
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        store.age(FREQUENCY_UNATTENDED_RETRY).await;
        assert!(
            restarted
                .background_frequency(1, false, &deferred)
                .await
                .unwrap()
        );
        let refused = deferred.clone();
        let not_now: Fetch = Arc::new(move |_| {
            refused.store(true, Ordering::Relaxed);
            Box::pin(async { None })
        });
        let background = restarted.background_reader(not_now, super::super::net::no_post(), false);
        assert!(
            !background
                .background_frequency(2, false, &deferred)
                .await
                .unwrap()
        );
        assert!(
            store
                .fetched(&frequency_history::job("GBSA", "rebase-bmrs"))
                .await
                .unwrap()
                .is_none()
        );
        // A restart after the retry window can recover from a transient
        // failure. Its old failure no longer overrides the real measurements.
        store.age(FREQUENCY_UNATTENDED_RETRY).await;
        let (fetch, post) = fake(calls.clone());
        let recovered = Power::new(fetch, post, store.clone(), true);
        assert!(
            recovered
                .background_frequency(1, true, &deferred)
                .await
                .unwrap()
        );
        let marker = store.fetched(&job).await.unwrap().unwrap();
        assert!(!marker.failed && marker.succeeded.is_some() && marker.covered.is_none());
        let area = recovered.area(1, Utc::now()).await.0;
        let sample = area.latest.unwrap();
        assert_eq!(
            store
                .frequency_at("CESA", "rebase-mavir", sample.at)
                .await
                .unwrap(),
            Some((sample.at, sample.hz))
        );
    }

    #[tokio::test]
    async fn foreground_cancels_frequency_background_without_a_failure_or_duplicate_lock() {
        let store = Store::in_memory().await.unwrap();
        let started = Arc::new(tokio::sync::Notify::new());
        let signal = started.clone();
        let hanging: Fetch = Arc::new(move |_| {
            let signal = signal.clone();
            Box::pin(async move {
                signal.notify_one();
                std::future::pending().await
            })
        });
        let calls = Arc::new(AtomicUsize::new(0));
        let (fetch, post) = fake(calls.clone());
        let live = Arc::new(Power::new(fetch, post.clone(), store.clone(), true));
        let background = live.background_reader(hanging, post, true);
        let deferred = Arc::new(AtomicBool::new(false));
        let flag = deferred.clone();
        let turn = tokio::spawn(async move {
            background
                .background_frequency(0, true, &flag)
                .await
                .unwrap()
        });
        started.notified().await;
        let foreground = live.foreground();
        assert!(
            !tokio::time::timeout(std::time::Duration::from_secs(2), turn)
                .await
                .unwrap()
                .unwrap()
        );
        assert!(deferred.load(Ordering::Relaxed));
        assert!(
            store
                .fetched(&frequency_history::job("NSA", "rebase-svk"))
                .await
                .unwrap()
                .is_none()
        );
        let area = live.area(0, Utc::now()).await.0;
        assert!(area.latest.is_some());
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        drop(foreground);
    }

    #[tokio::test]
    async fn refused_requests_contact_nothing() {
        let calls = Arc::new(AtomicUsize::new(0));
        let app = app(calls.clone()).await;
        for (path, host, expected) in [
            (SE3, "attacker.example", StatusCode::FORBIDDEN),
            (
                "/api/v1/live/frequency",
                "attacker.example",
                StatusCode::FORBIDDEN,
            ),
            (
                "/api/v1/live/production",
                "localhost",
                StatusCode::BAD_REQUEST,
            ),
            (
                "/api/v1/live/production?zone=../x",
                "localhost",
                StatusCode::NOT_FOUND,
            ),
        ] {
            assert_eq!(request(&app, path, host).await.0, expected, "{path}");
        }
        assert_eq!(calls.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn swedish_zones_answer_to_map_and_market_names() {
        for zone in ["SE1", "SE_1"] {
            assert_eq!(grid_entity(zone).as_deref(), Some("SE-SE1"));
        }
        assert_eq!(grid_entity("SE3").as_deref(), Some("SE-SE3"));
    }

    #[test]
    fn an_incomplete_day_is_left_out() {
        let start = midnight(NaiveDate::from_ymd_opt(2026, 3, 29).unwrap());
        let hour = |h| {
            let start = start + Duration::hours(h);
            Value::new(start, start + Duration::hours(1), 1000.0)
        };
        // The day the clocks go forward has 23 hours.
        let points: Vec<Value> = (0..23).map(hour).collect();
        assert_eq!(days("hydro", &points)[0].gwh, 23.0);
        assert!(days("hydro", &points[1..]).is_empty());
    }
}
