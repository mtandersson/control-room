//! The one collection behind the map and the Swedish view. Series are read one
//! at a time when they are due, paced to the APIs' limits, so the views fill
//! progressively. It runs for as long as the server does. Everything read is
//! kept in the database; the last days of it also in memory.
use super::catalog::{CATALOG, Catalog, PRICE};
use super::changes::Counts;
use super::entsoe;
use super::gb;
use super::grid::{self, Pace};
use super::national::{self, Exchanges};
use super::net::{Access, Fetch, allowed_in};
use super::rates;
use super::series::{Direct, Group, KEPT_DAYS, Keys, SeriesId, Spec, next_read, specs};
use super::sources::{self, Source};
use crate::rights::{Credit, PRIVATE_LIVE_EUROPE_SCOPE, PRIVATE_LIVE_SCOPE};
use crate::store::{Answer, Key, Measure, Status, Store, Value};
use chrono::{DateTime, Duration, NaiveDate, Utc};
use serde::Serialize;
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{Arc, OnceLock},
    time::Instant,
};
use tokio::sync::{Mutex, MutexGuard, watch};

/// A series read from ENTSO-E takes at most two requests, so this stays under
/// 200 a minute of the 400 that one token allows.
const ENTSOE_SPACING: std::time::Duration = std::time::Duration::from_millis(600);
/// Older flows and capacity are no longer shown as the latest ones.
pub(super) const SHOWN_HOURS: i64 = 12;
pub(super) const RETRY: Duration = Duration::minutes(5);
/// Reads that start this close to each other are waited for together.
const BURST: Duration = Duration::seconds(30);
/// But a page does not wait longer than this for all of them.
const BURST_LONGEST: Duration = Duration::minutes(1);
/// How long a read usually takes to answer.
const ANSWER: Duration = Duration::seconds(10);
/// How often a page asks while the first values are read, and at first while
/// there is nothing to look at.
const FILLING: Duration = Duration::seconds(5);
const EMPTY: Duration = Duration::seconds(1);
const EMPTY_LONGEST: std::time::Duration = std::time::Duration::from_secs(30);
/// Bound memory even when a source stops answering and its series no longer
/// gets replaced from storage. This never requires an observation read.
const PRUNE_INTERVAL: std::time::Duration = std::time::Duration::from_secs(60);

#[derive(Default)]
pub(super) struct Entry {
    /// `None` until a read succeeds; a failed read keeps the earlier values.
    pub values: Option<Vec<Value>>,
    /// When to read again; `None` has never been tried.
    pub due: Option<DateTime<Utc>>,
    pub failed: bool,
    /// Not to be picked again until the read under way has answered, however
    /// long that waits for its turn.
    pub reading: bool,
    pub requested: Option<DateTime<Utc>>,
    /// A page shows it as pending until the read has answered.
    pub awaited: bool,
    pub retry_gap: Option<(DateTime<Utc>, DateTime<Utc>)>,
    /// When earlier values were last asked for without getting all of them.
    pub tried: Option<DateTime<Utc>>,
    /// Where the values came from, as the rights registry names it.
    pub sources: Vec<&'static str>,
    /// Everything there was until then has been read.
    pub covered: Option<DateTime<Utc>>,
}
impl Entry {
    /// How far back the next read reaches: over what was missed, such as while
    /// the server was stopped, and all of it on the first one.
    pub fn lookback(&self, spec: &Spec, now: DateTime<Utc>) -> Duration {
        let reach = spec.reach(now);
        let again = Duration::hours(spec.window().0);
        self.covered.map_or(reach, |until| {
            let missed = (now - until).max(Duration::zero());
            (missed + again).min(reach)
        })
    }
    pub fn values(&self) -> &[Value] {
        self.values.as_deref().unwrap_or_default()
    }
    pub fn answered(&self) -> bool {
        self.values.is_some() || self.failed
    }
    /// What it adds to the progress: whether it has been answered, and failed.
    fn standing(&self) -> (bool, bool) {
        (self.answered(), self.failed)
    }
    pub fn status(&self) -> Status {
        match (&self.values, self.failed) {
            (Some(v), false) if v.is_empty() => Status::Unavailable,
            (Some(_), false) => Status::Ok,
            (Some(_), true) => Status::Stale,
            (None, true) => Status::Unavailable,
            (None, false) => Status::Pending,
        }
    }
}

#[derive(Default)]
pub(super) struct Cache {
    pub entries: BTreeMap<SeriesId, Entry>,
    last_pruned: Option<Instant>,
}
impl Cache {
    pub fn get(&self, entity: &str, name: &str) -> Option<&Entry> {
        self.entries.get(&SeriesId {
            entity: entity.to_owned(),
            name: name.to_owned(),
        })
    }
}

/// Whether the series is part of the map, and of the Swedish view.
pub(super) fn on_map(spec: &Spec) -> bool {
    spec.group <= Group::Capacity
}
pub(super) fn in_sweden(spec: &Spec) -> bool {
    spec.first || spec.own.is_some()
}

/// How far the collection has come, counted in reads.
#[derive(Serialize)]
#[cfg_attr(test, derive(utoipa::ToSchema))]
pub(super) struct Progress {
    /// A key to the Rebase Grid API is set. Without one the first collection is
    /// much slower.
    pub keyed: bool,
    /// Reads that have been tried, whether or not they succeeded. One that is
    /// tried again for a missing flow does not count meanwhile.
    pub read: usize,
    /// Those of `read` whose latest attempt failed.
    pub failed: usize,
    /// All reads that the collection consists of. While `read` is lower, values
    /// can still be on their way.
    pub total: usize,
}

pub(super) struct Collector {
    /// Must not wait for the Grid API's pace itself: the collection takes the
    /// turns that are to spare.
    pub fetch: Fetch,
    /// `fetch` authenticates to the Grid API.
    pub keyed: bool,
    /// Shared with the other views, which ask the Grid API when somebody looks.
    pub pace: Arc<Pace>,
    pub keys: Keys,
    exchanges: Exchanges,
    pub catalog: &'static Catalog,
    pub specs: Vec<Spec>,
    pub cache: Mutex<Cache>,
    /// When the collection began; never in a server that contacts no source.
    pub began: OnceLock<Instant>,
    pub store: Store,
    access: Access,
    /// Counts the changes that the open pages are to be told of.
    pub changes: watch::Sender<Counts>,
}

/// The grant that a value is shown under. The same provider may have one for
/// the whole overview or only for the Swedish zones.
pub(super) fn allowed(provider: &str, series: &str) -> Option<Credit> {
    let in_scope = |scope| allowed_in(scope, provider, series);
    in_scope(PRIVATE_LIVE_EUROPE_SCOPE).or_else(|| in_scope(PRIVATE_LIVE_SCOPE))
}
/// At least one source remains authorized; individual routes are checked too.
pub(super) fn reviewed() -> bool {
    crate::rights::private_live::can_cache_live()
}

impl Spec {
    fn has_route(&self, direct: bool) -> bool {
        if direct {
            self.direct.is_some()
        } else {
            !self.direct_only
        }
    }
    fn permitted(&self, direct: bool, access: &Access) -> bool {
        self.has_route(direct) && access.allows(&self.key(direct))
    }
    fn eligible(&self, keys: Keys, access: &Access) -> bool {
        self.permitted(false, access) || (keys.entsoe && self.permitted(true, access))
    }
    /// A persisted fetch marker is shared by direct and fallback routes.
    /// It does not record which one established continuous coverage. When
    /// either historically possible route loses permission, never use that
    /// marker to shorten a different route's next repair. Include direct
    /// even if its key is absent now (it may have been configured earlier).
    /// A single-source or direct-only job has no unrelated route to check.
    fn coverage_permitted(&self, access: &Access) -> bool {
        [false, true]
            .into_iter()
            .all(|route| !self.has_route(route) || self.permitted(route, access))
    }
}

/// What a source answered.
struct Reply {
    series: Vec<(Key, Vec<Value>)>,
    /// Some of the time asked for may be missing.
    partial: bool,
}

/// `other`, where `first` has nothing for any part of the interval. Intervals
/// are kept whole: an hourly value never overwrites a quarter.
pub(super) fn beside(first: &[Value], mut other: Vec<Value>) -> Vec<Value> {
    other.retain(|v| {
        let before = first.partition_point(|d| d.start < v.end);
        before == 0 || first[before - 1].end <= v.start
    });
    other
}

/// Both in order of time, the second only where the first has nothing.
pub(super) fn merge(first: Vec<Value>, other: Vec<Value>) -> Vec<Value> {
    let mut values = beside(&first, other);
    values.extend(first);
    values.sort_by_key(|v| v.start);
    values
}

/// Whether the time to read has come. Further ahead than any wait means that
/// the clock has been set back.
fn passed(spec: &Spec, due: DateTime<Utc>, now: DateTime<Utc>) -> bool {
    due <= now || due > now + spec.refresh().max(RETRY)
}

/// The shortest delivery interval. The longer ones begin with one of these.
pub(super) const INTERVAL_MS: i64 = 15 * 60 * 1000;
fn until_interval(now: DateTime<Utc>) -> Duration {
    // Rounded up, so that it has begun when the time is up.
    Duration::milliseconds(INTERVAL_MS - now.timestamp_millis().rem_euclid(INTERVAL_MS))
}

impl Collector {
    /// `fetch` must authenticate to the sources that `keys` and `keyed` name,
    /// and `exchanges` log in to EPİAŞ.
    pub fn new(
        fetch: Fetch,
        exchanges: Exchanges,
        keys: Keys,
        keyed: bool,
        pace: Arc<Pace>,
        store: Store,
    ) -> Self {
        let keys = Keys {
            epias: exchanges.epias.is_some(),
            ..keys
        };
        let specs = specs(&CATALOG, keys);
        let access = Access::default();
        let entries = specs
            .iter()
            .filter(|spec| !spec.eligible(keys, &access))
            .map(|spec| {
                (
                    spec.id.clone(),
                    Entry {
                        values: Some(Vec::new()),
                        ..Entry::default()
                    },
                )
            })
            .collect();
        Self {
            fetch,
            keyed,
            pace,
            keys,
            exchanges,
            catalog: &CATALOG,
            specs,
            cache: Mutex::new(Cache {
                entries,
                ..Cache::default()
            }),
            access,
            began: OnceLock::new(),
            store,
            changes: watch::Sender::default(),
        }
    }

    /// Restores stored series; each is read again when its own age says so.
    pub async fn restored(mut self) -> Self {
        let now = Utc::now();
        for spec in &self.specs {
            match self.stored(spec, now).await {
                Ok(entry) => {
                    let entries = &mut self.cache.get_mut().entries;
                    entries.insert(spec.id.clone(), entry);
                }
                Err(error) => {
                    eprintln!("Cannot read from the database: {error}");
                    break;
                }
            }
        }
        self
    }

    /// What the database has of the series in the days that are kept in memory.
    pub async fn stored(&self, spec: &Spec, now: DateTime<Utc>) -> Result<Entry, sqlx::Error> {
        if !(spec.permitted(false, &self.access) || spec.permitted(true, &self.access)) {
            return Ok(Entry {
                values: Some(Vec::new()),
                ..Entry::default()
            });
        }
        let from = now - spec.group.kept() - Duration::hours(1);
        let to = now + Duration::days(KEPT_DAYS);
        let mut entry = self.within(spec, from, to).await?;
        let Some(read) = self.store.fetched(&spec.job).await? else {
            // Another view may have stored some of it.
            entry.values = entry.values.filter(|v| !v.is_empty());
            return Ok(entry);
        };
        let values = entry.values.as_deref().unwrap_or_default();
        entry.due = Some(match read.succeeded {
            Some(at) if !read.failed => at + next_read(spec, values, at),
            _ => read.attempted + spec.retry(read.attempted),
        });
        if read.succeeded.is_none() {
            entry.values = entry.values.filter(|v| !v.is_empty());
        }
        entry.failed = read.failed;
        entry.covered = read
            .covered
            .filter(|_| spec.coverage_permitted(&self.access))
            .map(|(_, until)| until);
        Ok(entry)
    }

    /// The stored values that touch the range.
    async fn within(
        &self,
        spec: &Spec,
        from: DateTime<Utc>,
        to: DateTime<Utc>,
    ) -> Result<Entry, sqlx::Error> {
        if !(spec.permitted(false, &self.access) || spec.permitted(true, &self.access)) {
            return Ok(Entry {
                values: Some(Vec::new()),
                ..Entry::default()
            });
        }
        let mut found = self.store.read(spec.measure, &spec.area, from, to).await?;
        let mut of = |direct| {
            if !spec.permitted(direct, &self.access) {
                return Vec::new();
            }
            let key = spec.key(direct);
            let mut found = found.iter_mut();
            let own = found.find(|s| {
                (s.source.as_str(), s.unit.as_str()) == (key.source, key.unit)
                    && s.variant == key.variant
            });
            own.map(|s| std::mem::take(&mut s.values))
                .unwrap_or_default()
        };
        // Taken first, so what only one source has is never taken twice.
        let other = of(false);
        let first = of(true);
        let other = beside(&first, other);
        let some = |values: &Vec<Value>, direct| (!values.is_empty()).then(|| spec.source(direct));
        let sources = some(&first, true).into_iter().chain(some(&other, false));
        Ok(Entry {
            sources: sources.collect(),
            values: Some(merge(first, other)),
            ..Entry::default()
        })
    }

    /// Everything on the map around an earlier time than is kept in memory.
    pub async fn past(&self, at: DateTime<Utc>) -> Result<Cache, sqlx::Error> {
        let mut cache = Cache::default();
        for spec in self.specs.iter().filter(|s| on_map(s)) {
            let days = match spec.measure {
                Measure::ExchangeRate => rates::RATE_DAYS,
                _ => 2,
            };
            let (from, to) = (at - Duration::days(days), at + Duration::days(2));
            let entry = self.within(spec, from, to).await?;
            cache.entries.insert(spec.id.clone(), entry);
        }
        Ok(cache)
    }

    fn energinet_reader(&self, spec: &Spec) -> Option<&super::energinet_limit::Reader> {
        (spec.own == Some(Source::Energinet))
            .then_some(self.exchanges.energinet.as_ref())
            .flatten()
    }

    fn source_blocked(&self, spec: &Spec, now: DateTime<Utc>) -> bool {
        self.energinet_reader(spec)
            .is_some_and(|reader| reader.blocked(now))
    }

    /// The next series to read: those of the zones shown in most detail first,
    /// then untried ones in priority order, then the one that has been due
    /// longest. The clock on the wall decides, because it goes on while a
    /// computer sleeps.
    pub fn due(&self, cache: &Cache, now: DateTime<Utc>) -> Option<&Spec> {
        let waiting = self.specs.iter().filter_map(|spec| {
            if !spec.eligible(self.keys, &self.access) || self.source_blocked(spec, now) {
                return None;
            }
            let entry = cache.entries.get(&spec.id);
            if entry.is_some_and(|e| e.reading) {
                return None;
            }
            let Some(due) = entry.and_then(|e| e.due) else {
                return Some((!spec.first, None, spec));
            };
            passed(spec, due, now).then_some((!spec.first, Some(due), spec))
        });
        // The first of equals.
        let next = waiting.min_by_key(|&(later, due, _)| (later, due));
        next.map(|(.., spec)| spec)
    }

    /// Reads the series `back` from now. The Grid API is the
    /// fallback when ENTSO-E fails, has nothing or has only outdated flows.
    #[cfg(test)]
    async fn read(&self, spec: &Spec, back: Duration) -> Option<Reply> {
        self.read_with(spec, back, None).await
    }

    async fn read_with(
        &self,
        spec: &Spec,
        back: Duration,
        reserved: Option<&Fetch>,
    ) -> Option<Reply> {
        if !spec.eligible(self.keys, &self.access) {
            return None;
        }
        let now = Utc::now();
        if let Some(source) = spec.own {
            let series = match source {
                Source::Elpriset => {
                    let days = self.missing_prices(spec, now).await;
                    spec.permitted(false, &self.access).then_some(())?;
                    sources::elpriset(&self.fetch, &spec.area, &days, now).await
                }
                _ => {
                    source
                        .read(reserved.unwrap_or(&self.fetch), &spec.area, back, now)
                        .await
                }
            };
            return series.map(|series| Reply {
                series,
                partial: !source.whole(),
            });
        }
        if !matches!(spec.provider, "entsoe" | "jao" | "litgrid") {
            spec.permitted(false, &self.access).then_some(())?;
        }
        let whole = |points: Option<Vec<gb::Point>>| points.map(|p| (p, false));
        let own = match spec.id.name.as_str() {
            gb::DAY_AHEAD => Some(whole(gb::day_ahead(&self.fetch).await)),
            gb::INDEX => Some(whole(gb::market_index(&self.fetch, back, now).await)),
            gb::FLOW => Some(whole(
                gb::flow(&self.fetch, &spec.id.entity, back, now).await,
            )),
            name => match rates::read(&self.fetch, name, back, now).await {
                Some(rates) => Some(rates),
                None => national::read(&self.fetch, &self.exchanges, name, back, now).await,
            },
        };
        if let Some(points) = own {
            let value = |(start, end, value)| Value::new(start, end, value);
            return points.map(|(points, partial)| Reply {
                series: vec![(spec.key(false), points.into_iter().map(value).collect())],
                partial,
            });
        }
        let ahead = spec.window().1;
        let (start, end) = (now - back, now + Duration::hours(ahead));
        // The Grid API may lack some of what ENTSO-E itself would have given.
        let fallback = self.keys.entsoe && spec.direct.is_some();
        let from = |values, direct| Reply {
            series: vec![(spec.key(direct), values)],
            partial: fallback && !direct,
        };
        let mut direct = None;
        if let Some(route) = spec.direct.as_ref().filter(|_| self.keys.entsoe) {
            direct = self.read_entsoe(spec, route, start, end).await;
        }
        let shown = |values: &Vec<Value>| match spec.group {
            Group::Flow => values
                .last()
                .is_some_and(|v| now - v.start < Duration::hours(SHOWN_HOURS)),
            _ => !values.is_empty(),
        };
        if spec.direct_only || direct.as_ref().is_some_and(shown) {
            return direct.map(|values| from(values, true));
        }
        let grid = self.read_grid(spec, start, end).await;
        match (grid, direct) {
            (Some(grid), _) if !grid.is_empty() => Some(from(grid, false)),
            (_, Some(direct)) if !direct.is_empty() => Some(from(direct, true)),
            // An answer without values, unless the fallback failed: then the
            // read is retried and earlier values are kept.
            (grid, _) => grid.map(|values| from(values, false)),
        }
    }

    pub(super) async fn read_entsoe(
        &self,
        spec: &Spec,
        route: &Direct,
        start: DateTime<Utc>,
        end: DateTime<Utc>,
    ) -> Option<Vec<Value>> {
        use entsoe::Request;
        spec.permitted(true, &self.access).then_some(())?;
        let get = |request| entsoe::read(&self.fetch, request, start, end);
        let points = match route {
            Direct::Price(zone, currency) => get(Request::Price { zone, currency }).await?,
            Direct::Ntc(from, to) => get(Request::Ntc { from, to }).await?,
            Direct::Offered(from, to) => get(Request::Offered { from, to }).await?,
            Direct::Flow(from, to) => {
                let (forward, reverse) = tokio::join!(
                    get(Request::Flow { from, to }),
                    get(Request::Flow { from: to, to: from })
                );
                entsoe::net(&forward?, &reverse?)
            }
        };
        Some(
            points
                .into_iter()
                .filter(|&(at, (until, _))| until > start && at < end)
                .map(|(start, (end, value))| Value::new(start, end, value))
                .collect(),
        )
    }

    async fn read_grid(
        &self,
        spec: &Spec,
        start: DateTime<Utc>,
        end: DateTime<Utc>,
    ) -> Option<Vec<Value>> {
        spec.permitted(false, &self.access).then_some(())?;
        self.pace.spare(spec.first).await;
        spec.permitted(false, &self.access).then_some(())?;
        let wanted = grid::Wanted {
            entity: &spec.id.entity,
            name: &spec.id.name,
            provider: spec.provider,
            unit: spec.unit,
        };
        grid::values(&self.fetch, wanted, start, end).await
    }

    /// The days whose prices the zone's usual source lacks.
    async fn missing_prices(&self, spec: &Spec, now: DateTime<Utc>) -> Vec<NaiveDate> {
        let cache = self.cache.lock().await;
        let usual = cache.get(&spec.id.entity, PRICE);
        sources::missing_days(usual.map_or(&[], Entry::values), now)
    }

    /// The series that the same read gives.
    fn sharing<'a>(&'a self, spec: &'a Spec) -> impl Iterator<Item = &'a Spec> {
        self.specs.iter().filter(|s| s.job == spec.job)
    }

    /// Reads the series and stores what it answers. Returns whether the attempt failed.
    pub async fn refresh(&self, spec: &Spec) -> bool {
        if !spec.eligible(self.keys, &self.access) {
            return false;
        }
        // The only direct Energinet transport is a one-use reserved fetch.
        // If a concurrent caller, a persisted deadline or a failed local
        // reservation prevents the request, release the shared claim without
        // fabricating a failed fetch marker or changing coverage.
        let reserved = if let Some(reader) = self.energinet_reader(spec) {
            let Some(fetch) = reader.reserve().await else {
                let mut cache = self.cache.lock().await;
                for shared in self.sharing(spec) {
                    let entry = cache.entries.entry(shared.id.clone()).or_default();
                    entry.reading = false;
                    entry.requested = None;
                    entry.awaited = false;
                }
                return false;
            };
            Some(fetch)
        } else {
            None
        };
        let asked = Utc::now();
        if spec.own == Some(Source::Elpriset) && self.missing_prices(spec, asked).await.is_empty() {
            // Nothing to fill in for now.
            let mut cache = self.cache.lock().await;
            let entry = cache.entries.entry(spec.id.clone()).or_default();
            let before = entry.standing();
            entry.values.get_or_insert_default();
            entry.failed = false;
            entry.reading = false;
            entry.due = Some(asked + spec.refresh());
            if entry.standing() != before {
                self.tell(spec, true);
            }
            return false;
        }
        let (back, requested, tried, whole) = {
            let cache = self.cache.lock().await;
            let entry = cache.entries.get(&spec.id);
            let missing = entry
                .filter(|_| spec.coverage_permitted(&self.access))
                .map_or_else(|| spec.reach(asked), |e| e.lookback(spec, asked));
            let tried = entry.and_then(|e| e.tried);
            let rests = tried.is_some_and(|tried| !spec.history_again(tried, asked));
            let usual = if rests {
                missing.min(Duration::hours(spec.window().0))
            } else {
                missing
            };
            let requested = entry.and_then(|e| e.requested);
            // Include the interval containing the requested instant, even at
            // the oldest hour of the slider and across a slow collector queue.
            let back = requested.map_or(usual, |at| usual.max(asked - at + Duration::hours(1)));
            (back, requested, tried, back >= missing)
        };
        let mut tried = tried.filter(|_| !whole);
        let result = self.read_with(spec, back, reserved.as_deref()).await;
        let unattempted = match reserved {
            Some(reserved) => reserved.cancel_unused().await,
            None => false,
        };
        let mut failed = result.as_ref().is_none_or(|reply| reply.partial);
        let mut rights_filtered = false;
        let now = Utc::now();
        match result {
            Some(mut reply) => {
                // Keep fresh direct values even when the requested interval
                // is available only through the Grid API.
                if let Some(at) = requested.filter(|at| {
                    reply.series.iter().any(|(key, _)| key.source == "entsoe")
                        && !spec.direct_only
                        && *at < asked - Duration::hours(1)
                        && !reply
                            .series
                            .iter()
                            .flat_map(|(_, v)| v)
                            .any(|v| v.start <= *at && *at < v.end)
                }) && let Some(extra) = self
                    .read_grid(spec, at - Duration::hours(1), at + Duration::hours(1))
                    .await
                {
                    reply.series.push((spec.key(false), extra));
                }
                // Recheck all returned keys at the final retention boundary,
                // after every possible transport await (including the extra
                // Grid fallback above). An expired route does not erase the
                // raw records or mark another route as completely covered.
                let got = reply.series.len();
                reply.series.retain(|(key, _)| self.access.allows(key));
                rights_filtered = reply.series.len() != got;
                reply.partial |= rights_filtered;
                failed |= reply.partial;
                if reply.partial {
                    tried = Some(asked);
                }
                let whole = whole && !reply.partial;
                let values = reply.series.iter().flat_map(|(_, values)| values);
                let until = values.map(|v| v.end).max().map(|end| end.min(asked));
                let until = until.filter(|&until| whole && until > asked - back);
                let answer = Answer {
                    covers: until.map(|until| (asked - back, until)),
                    partial: rights_filtered,
                    ..Answer::new(&spec.job, reply.series)
                };
                // No attempt marker for a fully withheld result; still rebuild
                // the live entry below from any authorized stored fallback.
                if !rights_filtered || !answer.series.is_empty() {
                    self.store.save(answer, Utc::now()).await;
                }
            }
            None if spec.eligible(self.keys, &self.access) => {
                if unattempted {
                    failed = false;
                } else {
                    self.store.save_failure(&spec.job, now).await;
                }
            }
            None => {
                rights_filtered = true;
                failed = false;
            }
        }
        for spec in self.sharing(spec) {
            let stored = self.stored(spec, now).await;
            let mut cache = self.cache.lock().await;
            let entry = cache.entries.entry(spec.id.clone()).or_default();
            let retry_gap = entry.retry_gap;
            let before = entry.standing();
            let mut changed = std::mem::take(&mut entry.awaited);
            match stored {
                Ok(mut stored) => {
                    if rights_filtered {
                        stored.covered = None;
                        stored.due = Some(now + spec.retry(now));
                    }
                    changed |= (&stored.values, &stored.sources) != (&entry.values, &entry.sources);
                    *entry = stored;
                }
                Err(error) => {
                    eprintln!("Cannot read from the database: {error}");
                    entry.failed = true;
                    entry.reading = false;
                    entry.due = Some(now + spec.retry(now));
                }
            }
            failed |= entry.failed;
            entry.requested = None;
            entry.tried = tried;
            entry.retry_gap = if requested.is_some() {
                Some((asked - back, now + RETRY))
            } else {
                retry_gap
            };
            let progress = entry.standing() != before;
            if changed || progress {
                self.tell(spec, progress);
            }
        }
        failed
    }

    /// Tells the open pages that the series has changed, or how far its reads
    /// have come (`progress`), which the map shows for every series.
    fn tell(&self, spec: &Spec, progress: bool) {
        let europe = progress || on_map(spec);
        let sweden = in_sweden(spec);
        // A series that affects neither answer need not wake any listener.
        if europe || sweden {
            self.changes.send_modify(|counts| {
                counts.europe += u64::from(europe);
                counts.sweden += u64::from(sweden);
            });
        }
    }

    /// Prioritise the first map/Sweden reads. A sustained outage must not keep
    /// every later dataset empty forever: after startup use the shared pace's
    /// bounded fair background turns, not a requirement that every job be idle.
    pub(super) async fn ready_for_background(&self) -> bool {
        if !reviewed() {
            return false;
        }
        let cache = self.cache.lock().await;
        let begun = self.began.get().is_some_and(|at| {
            at.elapsed() >= std::time::Duration::from_secs(if self.keyed { 120 } else { 1800 })
        });
        begun
            || self
                .specs
                .iter()
                .filter(|spec| {
                    spec.eligible(self.keys, &self.access)
                        && !self
                            .energinet_reader(spec)
                            .is_some_and(|reader| reader.remaining(Utc::now()) > Duration::zero())
                        && (on_map(spec) || spec.first)
                })
                .all(|spec| {
                    cache
                        .entries
                        .get(&spec.id)
                        .is_some_and(|entry| entry.answered())
                })
    }

    /// Takes the next series that is due, with those that the same read gives,
    /// so that they are not picked again until it has answered.
    async fn claim(&self) -> Option<&Spec> {
        if !reviewed() {
            return None;
        }
        let mut cache = self.cache.lock().await;
        let now = Utc::now();
        self.prune_recent(&mut cache, now, Instant::now());
        let next = self.due(&cache, now)?;
        for spec in self.sharing(next) {
            let entry = cache.entries.entry(spec.id.clone()).or_default();
            entry.due = Some(now + spec.refresh());
            entry.reading = true;
        }
        Some(next)
    }

    /// Reads each series when it is due, for as long as the server runs.
    pub async fn collect(self: Arc<Self>, worker: super::health::Worker) {
        loop {
            worker.beat();
            let mut spacing = self.pace.spacing;
            if let Some(spec) = self.claim().await {
                if spec.own.is_some() {
                    // Seldom asked, and each on its own.
                    spacing = std::time::Duration::ZERO;
                } else if self.keys.entsoe && spec.direct.is_some() {
                    // Series only the Grid API has keep its pace.
                    spacing = ENTSOE_SPACING;
                }
                let (this, id) = (self.clone(), spec.id.clone());
                // Concurrent reads, spaced starts: a slow series holds up nobody.
                let attempt = worker.attempt();
                tokio::spawn(async move {
                    if let Some(spec) = this.specs.iter().find(|s| s.id == id) {
                        attempt.finish(this.refresh(spec).await);
                    }
                });
            }
            tokio::time::sleep(spacing).await;
        }
    }

    /// What is left when nothing may be shown: every series is unavailable.
    pub fn withheld(&self) -> Cache {
        let entry = || Entry {
            failed: true,
            ..Entry::default()
        };
        let entries = self.specs.iter().map(|s| (s.id.clone(), entry()));
        Cache {
            entries: entries.collect(),
            ..Cache::default()
        }
    }

    /// The configured catalog bounds the number of entries. Their vectors
    /// are replaced on each durable read; trim any expired intervals that
    /// remain when a provider is quiet. The exact window is the same as
    /// `stored`, with the complete overlapping interval retained.
    fn prune_recent(&self, cache: &mut Cache, now: DateTime<Utc>, tick: Instant) {
        if cache
            .last_pruned
            .is_some_and(|last| tick.saturating_duration_since(last) < PRUNE_INTERVAL)
        {
            return;
        }
        cache.last_pruned = Some(tick);
        for spec in &self.specs {
            let Some(entry) = cache.entries.get_mut(&spec.id) else {
                continue;
            };
            let before = entry.status();
            let Some(values) = entry.values.as_mut() else {
                continue;
            };
            let from = now - spec.group.kept() - Duration::hours(1);
            let to = now + Duration::days(KEPT_DAYS);
            values.retain(|value| {
                value.end.timestamp() > from.timestamp() && value.start.timestamp() < to.timestamp()
            });
            // Avoid frequent reallocations as a rolling window advances.
            if values.capacity() > values.len().saturating_mul(2) {
                values.shrink_to_fit();
            }
            if values.is_empty() {
                entry.sources.clear();
            }
            // A previously successful empty answer remains answered; due,
            // pending/reading and source failure/coverage are not changed.
            if entry.status() != before {
                self.tell(spec, false);
            }
        }
    }

    /// The values in memory, emptied once the review has ended.
    pub async fn current(&self) -> MutexGuard<'_, Cache> {
        let mut cache = self.cache.lock().await;
        if !reviewed() {
            *cache = self.withheld();
        } else {
            self.prune_recent(&mut cache, Utc::now(), Instant::now());
            for spec in &self.specs {
                if !spec.coverage_permitted(&self.access)
                    && let Some(entry) = cache.entries.get_mut(&spec.id)
                {
                    entry.covered = None;
                }
                if let Some(entry) = cache.entries.get_mut(&spec.id)
                    && entry.sources.iter().any(|source| {
                        ![false, true].into_iter().any(|direct| {
                            spec.source(direct) == *source && spec.permitted(direct, &self.access)
                        })
                    })
                {
                    // The merged values do not carry individual source IDs.
                    // Reconstruct from raw, still-authorized series (including
                    // overlapping fallback that was not selected before).
                    let now = Utc::now();
                    let from = now - spec.group.kept() - Duration::hours(1);
                    let to = now + Duration::days(KEPT_DAYS);
                    let mut rebuilt = self.within(spec, from, to).await.unwrap_or_else(|_| Entry {
                        values: Some(Vec::new()),
                        ..Entry::default()
                    });
                    rebuilt.reading = entry.reading;
                    rebuilt.requested = entry.requested;
                    rebuilt.awaited = entry.awaited;
                    // Do not use a previous fetch marker that could have been
                    // supplied by the expired source as proof of coverage.
                    rebuilt.due = Some(now);
                    *entry = rebuilt;
                }
            }
        }
        cache
    }

    /// How long until a view of the `shown` series is worth asking for again:
    /// when the next of them have been read, or when the next delivery interval
    /// begins, since other prices apply from then on. Sooner while the first
    /// values are read (`filling`), most of all when there are none (`empty`).
    pub fn next_change(
        &self,
        cache: &Cache,
        now: DateTime<Utc>,
        shown: impl Fn(&Spec) -> bool,
        filling: bool,
        empty: bool,
    ) -> Duration {
        let interval = until_interval(now);
        let Some(began) = self.began.get().filter(|_| reviewed()) else {
            // Nothing is read.
            return interval;
        };
        if filling {
            let waiting = empty && began.elapsed() < EMPTY_LONGEST;
            return interval.min(if waiting { EMPTY } else { FILLING });
        }
        let mut jobs = BTreeSet::new();
        let specs = self
            .specs
            .iter()
            .filter(|s| s.eligible(self.keys, &self.access) && shown(s));
        let mut reads: Vec<Duration> = specs
            .filter(|s| jobs.insert(&s.job))
            .map(|s| {
                let cooldown = self
                    .energinet_reader(s)
                    .map_or(Duration::zero(), |reader| reader.remaining(now));
                if cooldown > Duration::zero() {
                    return cooldown.min(interval);
                }
                match cache.entries.get(&s.id) {
                    Some(Entry {
                        due: Some(due),
                        reading: false,
                        ..
                    }) if !passed(s, *due, now) => *due - now,
                    // Being read, or about to be.
                    _ => Duration::zero(),
                }
            })
            .collect();
        reads.sort_unstable();
        let Some(&first) = reads.first() else {
            return interval;
        };
        let last = reads.iter().fold(
            first,
            |last, &read| {
                if read - last <= BURST { read } else { last }
            },
        );
        // Those that wait for their turn start one at a time.
        let queued = reads.iter().take_while(|read| read.is_zero()).count();
        let turns = self.pace.spacing * u32::try_from(queued).unwrap_or(u32::MAX);
        let turns = Duration::from_std(turns).unwrap_or(BURST_LONGEST);
        let read = (last + turns + ANSWER).min(first + BURST_LONGEST);
        read.min(interval)
    }

    pub fn progress(&self, cache: &Cache) -> Progress {
        let (mut read, mut failed) = (0, 0);
        let mut jobs = BTreeSet::new();
        for spec in &self.specs {
            if !spec.eligible(self.keys, &self.access) {
                continue;
            }
            if jobs.insert(&spec.job)
                && let Some(entry) = cache.entries.get(&spec.id)
            {
                read += usize::from(entry.answered());
                failed += usize::from(entry.failed);
            }
        }
        Progress {
            keyed: self.keyed,
            read,
            failed,
            total: jobs.len(),
        }
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::super::net::Post;
    use super::super::net::iso;
    use super::super::series::FLOW;
    use super::*;
    use chrono::DurationRound;
    use reqwest::Url;
    use serde_json::{Value as Json_, json};
    use std::sync::atomic::{AtomicUsize, Ordering};

    pub fn collector_of(fetch: Fetch, epias: Option<Post>, keys: Keys, store: Store) -> Collector {
        let pace = Arc::new(Pace::of(std::time::Duration::ZERO, 1));
        let exchanges = Exchanges {
            epias,
            elma: Some(super::super::elma::fake_call()),
            ..Default::default()
        };
        Collector::new(fetch, exchanges, keys, true, pace, store)
    }
    pub async fn service(fetch: Fetch) -> Collector {
        with_keys(fetch, Keys::default()).await
    }
    pub async fn with_keys(fetch: Fetch, keys: Keys) -> Collector {
        collector_of(fetch, None, keys, Store::in_memory().await.unwrap())
    }
    pub const ENTSOE: Keys = Keys {
        entsoe: true,
        epias: false,
        fingrid: false,
    };

    /// Reads everything once.
    pub async fn read_all(collector: &Collector) {
        while let Some(spec) = collector.claim().await {
            collector.refresh(spec).await;
        }
    }

    /// Invented values only: 10 forward, 20 reverse, 30 for anything else.
    pub fn fake(calls: Arc<AtomicUsize>) -> Fetch {
        Arc::new(move |url: Url| {
            calls.fetch_add(1, Ordering::SeqCst);
            if url.host_str() != Some("grid.rebase.energy") {
                let body = sources::fake(&url)
                    .or_else(|| national::fake(&url))
                    .or_else(|| rates::fake(&url))
                    .or_else(|| super::super::elma::fake(&url))
                    .or_else(|| gb::fake(&url));
                return Box::pin(async move { body });
            }
            let path: Vec<&str> = url.path().split('/').collect();
            let (entity, name) = (path[4].to_owned(), path[6].to_owned());
            let provider = url
                .query_pairs()
                .find(|(k, _)| k == "provider")
                .unwrap()
                .1
                .into_owned();
            let unit = if name == PRICE { "EUR/MWh" } else { "MW" };
            let value = if name.ends_with("forward") {
                10.0
            } else if name.ends_with("reverse") {
                20.0
            } else {
                30.0
            };
            let points: Vec<Json_> = (-40..=1)
                .map(|h| {
                    // Whole hours, so that a second read answers the same.
                    let at = Utc::now() + Duration::hours(h);
                    let at = at.duration_trunc(Duration::hours(1)).unwrap();
                    json!({"valid_time": iso(at), "value": value})
                })
                .collect();
            let body = json!({"entity":entity,"name":name,"provider":provider,"unit":unit,
                "resolution":"PT1H","points":points});
            Box::pin(async move { Some(serde_json::to_vec(&body).unwrap()) })
        })
    }

    /// ENTSO-E answers prices and flows for France only; anything else it has
    /// nothing for. The Grid API answers as `fake` does.
    pub fn with_platform(calls: Arc<AtomicUsize>) -> Fetch {
        use crate::live::entsoe::tests::{MW, document, period, point};
        let grid = fake(calls);
        Arc::new(move |url: Url| {
            if url.host_str() != Some(entsoe::HOST) {
                return grid(url);
            }
            let get = |key: &str| {
                let found = url.query_pairs().find(|(k, _)| k == key);
                found.map(|(_, v)| v.into_owned()).unwrap_or_default()
            };
            let (from, to) = (get("out_Domain"), get("in_Domain"));
            let stamp = |h: i64| {
                (Utc::now() + Duration::hours(h))
                    .format("%Y-%m-%dT%H:00Z")
                    .to_string()
            };
            let france = "10YFR-RTE------C";
            let one = |unit: &str, element: &str, value| {
                let p = period(&stamp(-3), &stamp(2), "PT60M", &point(1, element, value));
                document(&from, &to, unit, &p)
            };
            let body = match get("documentType").as_str() {
                "A44" if from == france => one(
                    "<contract_MarketAgreement.type>A01</contract_MarketAgreement.type><currency_Unit.name>EUR</currency_Unit.name><price_Measure_Unit.name>MWH</price_Measure_Unit.name>",
                    "price.amount",
                    77.0,
                ),
                "A44" if from == "10Y1001C--000182" => one(
                    "<contract_MarketAgreement.type>A01</contract_MarketAgreement.type><currency_Unit.name>UAH</currency_Unit.name><price_Measure_Unit.name>MWH</price_Measure_Unit.name>",
                    "price.amount",
                    5000.0,
                ),
                "A11" if to == "10Y1001A1001A83F" => one(MW, "quantity", 300.0),
                "A11" if from == "10Y1001A1001A83F" => one(MW, "quantity", 0.0),
                "A11" if from == france => one(MW, "quantity", 500.0),
                "A11" if to == france => one(MW, "quantity", 100.0),
                "A31" if get("auction.Type") == "A01" && from == "10Y1001A1001A39I" => {
                    one(MW, "quantity", 900.0)
                }
                _ => "<Acknowledgement_MarketDocument><Reason><code>999</code></Reason></Acknowledgement_MarketDocument>".into(),
            };
            Box::pin(async move { Some(body.into_bytes()) })
        })
    }

    #[tokio::test]
    async fn collection_keeps_its_pace_and_goes_on_when_nobody_looks() {
        let calls = Arc::new(AtomicUsize::new(0));
        let count = fake(calls.clone());
        // Sweden's own sources are not held to the Grid API's pace.
        let grid: Fetch = Arc::new(move |url| {
            if url.host_str() == Some(grid::HOST) {
                return count(url);
            }
            Box::pin(async { None })
        });
        let mut service = service(grid).await;
        service.pace = Arc::new(Pace::of(std::time::Duration::from_millis(20), 1));
        let service = Arc::new(service);
        let started = std::time::Instant::now();
        let task = tokio::spawn(service.clone().collect(super::super::health::Worker::new(
            true,
            std::time::Duration::from_secs(30),
        )));
        while calls.load(Ordering::SeqCst) < 10 {
            tokio::time::sleep(std::time::Duration::from_millis(1)).await;
        }
        task.abort();
        assert!(started.elapsed() >= service.pace.spacing * 9);

        let service = with_keys(fake(Arc::default()), Keys::default()).await;
        read_all(&service).await;
        let mut cache = service.cache.lock().await;
        assert!(service.due(&cache, Utc::now()).is_none());
        let later = Utc::now() + Duration::hours(1);
        assert!(service.due(&cache, later).is_some());
        // A read that still waits for its turn is not started again.
        cache.entries.values_mut().for_each(|e| e.reading = true);
        assert!(service.due(&cache, later).is_none());
        cache.entries.values_mut().for_each(|e| e.reading = false);
        // The clock has been set back by a day.
        let earlier = Utc::now() - Duration::days(1);
        assert!(service.due(&cache, earlier).is_some());
    }

    #[tokio::test]
    async fn the_next_change_is_a_read_or_the_next_interval() {
        let mut service = service(fake(Arc::default())).await;
        // Read seldom, so that the listed times are all within the usual wait.
        service
            .specs
            .retain(|s| s.group == Group::Capacity && s.own.is_none());
        let now: DateTime<Utc> = "2026-01-05T10:01:00Z".parse().unwrap();
        let cache = |dues: &[i64]| {
            // What is not listed is read again in an hour.
            let dues = dues.iter().copied().chain(std::iter::repeat(3600));
            let entries = service.specs.iter().zip(dues).map(|(spec, due)| {
                let entry = Entry {
                    due: Some(now + Duration::seconds(due)),
                    ..Entry::default()
                };
                (spec.id.clone(), entry)
            });
            Cache {
                entries: entries.collect(),
                ..Cache::default()
            }
        };
        let wait = |cache: &Cache, filling, empty| {
            let next = service.next_change(cache, now, |_| true, filling, empty);
            next.num_seconds()
        };
        // Without a collection there is nothing to wait for but the interval
        // that begins at 10:15.
        assert_eq!(wait(&cache(&[-60]), true, true), 14 * 60);
        service.began.set(Instant::now()).unwrap();
        assert_eq!(wait(&cache(&[]), true, true), 1);
        assert_eq!(wait(&cache(&[]), true, false), 5);

        let seconds = |dues: &[i64]| wait(&cache(dues), false, false);
        assert_eq!(seconds(&[]), 14 * 60);
        // One read, with time to answer.
        assert_eq!(seconds(&[300]), 310);
        // Late, so it is on its way. So is one that is being read.
        assert_eq!(seconds(&[-60]), 10);
        let mut reading = cache(&[]);
        reading.entries.values_mut().next().unwrap().reading = true;
        assert_eq!(wait(&reading, false, false), 10);
        // The clock has been set back by a day.
        assert_eq!(seconds(&[86_400]), 10);
        // Together with those that follow it closely, but not for ever.
        assert_eq!(seconds(&[300, 320, 400]), 330);
        let row: Vec<i64> = (0..20).map(|i| 300 + 20 * i).collect();
        assert_eq!(seconds(&row), 360);
        // A new price does not wait for a read.
        assert_eq!(seconds(&[13 * 60 + 55]), 14 * 60);
        let start = until_interval("2026-01-05T10:15:00Z".parse().unwrap());
        assert_eq!(start.num_minutes(), 15);

        // Three that wait for their turns.
        let queue = cache(&[0, 0, 0]);
        service.pace = Arc::new(Pace::of(std::time::Duration::from_secs(5), 1));
        let next = service.next_change(&queue, now, |_| true, false, false);
        assert_eq!(next.num_seconds(), 25);
    }

    #[tokio::test]
    async fn rolling_cache_prunes_quiet_series_without_sql_or_schedule_changes() {
        let calls = Arc::new(AtomicUsize::new(0));
        let mut service = service(fake(calls.clone())).await;
        // Cover the ordinary horizon and the longer, differently sized FX,
        // settlement and monthly horizons rather than assuming seven days.
        let mut seen = BTreeSet::new();
        service.specs.retain(|spec| seen.insert(spec.group));
        let now = Utc::now().duration_trunc(Duration::hours(1)).unwrap();
        let to = now + Duration::days(KEPT_DAYS);
        let tick = Instant::now();
        let due = now + Duration::hours(1);
        {
            let mut cache = service.cache.lock().await;
            for spec in &service.specs {
                let from = now - spec.group.kept() - Duration::hours(1);
                let mut values = Vec::with_capacity(100);
                values.extend([
                    Value::new(from - Duration::hours(1), from, 1.),
                    Value::new(
                        from - Duration::minutes(30),
                        from + Duration::minutes(30),
                        2.,
                    ),
                    Value::new(now, now + Duration::hours(1), 0.),
                    Value::new(to - Duration::minutes(30), to + Duration::minutes(30), 3.),
                    Value::new(to, to + Duration::hours(1), 4.),
                ]);
                cache.entries.insert(
                    spec.id.clone(),
                    Entry {
                        values: Some(values),
                        due: Some(due),
                        reading: true,
                        awaited: true,
                        requested: Some(now),
                        retry_gap: Some((from, due)),
                        tried: Some(now),
                        covered: Some(now),
                        sources: vec![spec.source(false)],
                        ..Entry::default()
                    },
                );
            }
            // Closing SQLite proves pruning and its skipped hot hit don't
            // consult the store even after every source goes quiet.
            service.store.reader_pool().close().await;
            service.prune_recent(&mut cache, now, tick);
            for spec in &service.specs {
                let entry = &cache.entries[&spec.id];
                assert_eq!(
                    entry
                        .values()
                        .iter()
                        .map(|value| value.value)
                        .collect::<Vec<_>>(),
                    [2., 0., 3.]
                );
                assert_eq!(entry.due, Some(due));
                assert_eq!(
                    (entry.requested, entry.tried, entry.covered),
                    (Some(now), Some(now), Some(now))
                );
                assert!(
                    entry.reading && entry.awaited && entry.retry_gap.is_some() && entry.answered()
                );
            }
            let later = now + Duration::days(1000);
            service.prune_recent(
                &mut cache,
                later,
                tick + PRUNE_INTERVAL - std::time::Duration::from_secs(1),
            );
            assert!(
                service
                    .specs
                    .iter()
                    .all(|spec| cache.entries[&spec.id].values().len() == 3)
            );
            service.prune_recent(&mut cache, later, tick + PRUNE_INTERVAL);
            for spec in &service.specs {
                let entry = &cache.entries[&spec.id];
                assert_eq!(entry.status(), Status::Unavailable);
                assert!(entry.values().is_empty() && entry.sources.is_empty() && entry.answered());
                assert_eq!(entry.due, Some(due));
                assert_eq!(
                    (entry.requested, entry.tried, entry.covered),
                    (Some(now), Some(now), Some(now))
                );
                assert!(entry.reading && entry.awaited && entry.retry_gap.is_some());
            }
        }
        assert_eq!(calls.load(Ordering::SeqCst), 0);
    }

    #[tokio::test]
    async fn stored_series_survive_a_restart_and_are_not_read_again() {
        let first = service(fake(Arc::default())).await;
        let test = |s: &&Spec| s.id.entity == "FR" && s.id.name == PRICE;
        let spec = first.specs.iter().find(test).unwrap();
        first.refresh(spec).await;
        let before = first.cache.lock().await.entries[&spec.id].values.clone();
        assert!(before.as_ref().is_some_and(|v| !v.is_empty()));

        let start = || {
            collector_of(
                fake(Arc::default()),
                None,
                Keys::default(),
                first.store.clone(),
            )
            .restored()
        };
        let second = start().await;
        let cache = second.cache.lock().await;
        assert_eq!(cache.entries[&spec.id].values, before);
        // Fresh enough: the next read is for something else.
        assert!(cache.entries[&spec.id].due.unwrap() > Utc::now());
        // Not after a while, and then from where the last one ended.
        first.store.age(Duration::days(2)).await;
        let entry = &start().await.cache.into_inner().entries[&spec.id];
        assert!(entry.due.unwrap() < Utc::now());
        assert_eq!(entry.lookback(spec, Utc::now()).num_hours(), 72);
    }

    #[tokio::test]
    async fn what_another_read_has_stored_is_shown_but_still_read() {
        let service = service(fake(Arc::default())).await;
        let spec = service.specs.iter().find(|s| s.first).unwrap();
        let now = Utc::now();
        let nothing = service.stored(spec, now).await.unwrap();
        assert!(nothing.values.is_none());
        let value = Value::new(now - Duration::hours(1), now, 5.0);
        let answer = Answer::new("another", vec![(spec.key(false), vec![value])]);
        service.store.save(answer, now).await;
        let entry = service.stored(spec, now).await.unwrap();
        assert_eq!((entry.values().len(), entry.status()), (1, Status::Ok));
        assert!(entry.due.is_none() && entry.covered.is_none());
        // It outlives a first read that fails.
        service.store.save_failure(&spec.job, now).await;
        let entry = service.stored(spec, now).await.unwrap();
        assert_eq!((entry.values().len(), entry.status()), (1, Status::Stale));
    }

    #[tokio::test]
    async fn pages_are_told_only_of_what_has_changed_for_them() {
        let service = service(fake(Arc::default())).await;
        let told = async |spec: &Spec| {
            let before = *service.changes.borrow();
            service.refresh(spec).await;
            let after = *service.changes.borrow();
            (after.europe > before.europe, after.sweden > before.sweden)
        };
        let mut specs = service.specs.iter();
        let load = specs.find(|s| s.group == Group::Load && in_sweden(s));
        let load = load.unwrap();
        // The first answer also moves the progress on the map.
        assert_eq!(told(load).await, (true, true));
        assert_eq!(told(load).await, (false, false));
        let forget = async |id: &SeriesId| {
            let mut cache = service.cache.lock().await;
            cache.entries.get_mut(id).unwrap().values = Some(Vec::new());
        };
        forget(&load.id).await;
        assert_eq!(told(load).await, (false, true));

        let mut specs = service.specs.iter();
        let flow = specs.find(|s| on_map(s) && !in_sweden(s)).unwrap();
        assert_eq!(told(flow).await, (true, false));
        assert_eq!(told(flow).await, (false, false));
        // A page shows it as being read, and must hear when it is not.
        let mut cache = service.cache.lock().await;
        cache.entries.get_mut(&flow.id).unwrap().awaited = true;
        drop(cache);
        assert_eq!(told(flow).await, (true, false));
    }

    #[tokio::test]
    async fn committed_collector_update_reaches_an_open_http_event_stream() {
        use axum::{body::Body, http::Request};
        use futures_util::StreamExt;
        use tower::ServiceExt;

        let service = Arc::new(service(fake(Arc::default())).await);
        let (closing, rx) = watch::channel(false);
        let response = super::super::changes::router(service.clone(), rx)
            .oneshot(
                Request::builder()
                    .uri("/api/v1/live/changes")
                    .header("host", "localhost")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), 200);
        let mut events = response.into_body().into_data_stream();
        assert_eq!(events.next().await.unwrap().unwrap(), "data: []\n\n");

        let spec = service
            .specs
            .iter()
            .find(|s| s.id.entity == "FR" && s.id.name == PRICE)
            .unwrap();
        service.refresh(spec).await;
        // Read the committed values from SQLite, not just the collector cache.
        let stored = service.stored(spec, Utc::now()).await.unwrap();
        assert!(!stored.values().is_empty());
        let event = tokio::time::timeout(std::time::Duration::from_secs(3), events.next())
            .await
            .expect("a committed answer is pushed before the next heartbeat")
            .unwrap()
            .unwrap();
        let event = std::str::from_utf8(&event).unwrap();
        let answers: Vec<String> =
            serde_json::from_str(event.trim().strip_prefix("data: ").unwrap()).unwrap();
        assert!(answers.iter().any(|answer| answer == "europe"));
        closing.send_replace(true);
        assert!(events.next().await.is_none());
    }

    #[tokio::test]
    async fn unrelated_values_do_not_wake_live_stream_listeners() {
        let mut service = service(fake(Arc::default())).await;
        let index = service
            .specs
            .iter()
            .position(|spec| spec.group == Group::Load)
            .unwrap();
        // All configured collector series currently affect at least one of
        // these answers. Model a future non-Swedish load series for this guard.
        service.specs[index].first = false;
        service.specs[index].own = None;
        let spec = &service.specs[index];
        assert!(!on_map(spec) && !in_sweden(spec));
        let mut listener = service.changes.subscribe();
        service.tell(spec, false);
        assert!(!listener.has_changed().unwrap());
        // Progress still affects the overview, regardless of the series.
        service.tell(spec, true);
        assert!(listener.has_changed().unwrap());
        assert_eq!(listener.borrow_and_update().europe, 1);
        assert_eq!(listener.borrow().sweden, 0);
    }

    #[tokio::test]
    async fn the_swedish_zones_pass_the_queue_for_the_grid_api() {
        let asked = Arc::new(std::sync::Mutex::new(Vec::new()));
        let seen = asked.clone();
        let fetch: Fetch = Arc::new(move |url: Url| {
            seen.lock().unwrap().push(url.path().to_owned());
            Box::pin(async { None })
        });
        let mut service = service(fetch).await;
        service.pace = Arc::new(Pace::of(std::time::Duration::from_millis(20), 1));
        let flows = service.specs.iter().filter(|s| s.id.name == FLOW).take(8);
        let load = service.specs.iter().filter(|s| s.group == Group::Load);
        let reads = flows.chain(load.take(1)).map(|s| service.refresh(s));
        futures_util::future::join_all(reads).await;
        let asked = asked.lock().unwrap();
        let place = asked.iter().position(|path| path.contains("SE-SE1"));
        // After the one that went at once, and the one whose turn was next.
        assert!(place.is_some_and(|place| place <= 2), "{asked:?}");
        assert_eq!(asked.len(), 9);
    }

    #[tokio::test]
    async fn what_was_not_read_is_asked_for_again() {
        // Moldova's exchange fails for all days but today, and flows are empty.
        let other = fake(Arc::default());
        let fetch: Fetch = Arc::new(move |url: Url| {
            let today = Utc::now().with_timezone(&chrono_tz::Europe::Chisinau);
            let today = format!("Data={}", today.date_naive());
            let old = url.host_str() == Some("opem.md") && !url.as_str().contains(&today);
            let flow = url.path().contains(FLOW);
            let answer = other(url);
            Box::pin(async move {
                let mut body: Vec<u8> = answer.await.filter(|_| !old)?;
                if flow {
                    let mut page: Json_ = serde_json::from_slice(&body).ok()?;
                    page["points"] = json!([]);
                    body = serde_json::to_vec(&page).ok()?;
                }
                Some(body)
            })
        });
        let service = service(fetch).await;
        let find = |test: &dyn Fn(&Spec) -> bool| service.specs.iter().find(|s| test(s)).unwrap();
        let flow = find(&|s| s.id.name == FLOW);
        let france = find(&|s| s.id.entity == "FR" && s.id.name == PRICE);
        for (spec, days) in [(flow, KEPT_DAYS), (france, 1)] {
            service.refresh(spec).await;
            let entry = &service.cache.lock().await.entries[&spec.id];
            assert!(!entry.failed);
            let back = entry.lookback(spec, Utc::now()).num_hours();
            assert_eq!(back, 24 * days, "{}", spec.id.entity);
        }
    }

    #[tokio::test]
    async fn nothing_direct_and_a_failed_fallback_is_retried() {
        let platform = with_platform(Arc::default());
        let fetch: Fetch = Arc::new(move |url: Url| {
            if url.host_str() == Some(entsoe::HOST) {
                platform(url)
            } else {
                Box::pin(async { None })
            }
        });
        let service = with_keys(fetch, ENTSOE).await;
        let spain = service.specs.iter().find(|s| s.id.entity == "ES").unwrap();
        assert!(service.read(spain, Duration::days(1)).await.is_none());
    }

    #[tokio::test]
    async fn without_a_token_entsoe_is_never_asked() {
        let service = service(with_platform(Arc::default())).await;
        assert!(service.specs.iter().all(|s| !s.direct_only));
        let price = |zone: &str| {
            service
                .specs
                .iter()
                .find(|s| s.id.entity == zone && s.id.name == PRICE)
        };
        assert!(price("CY").is_none());
        let reply = service
            .read(price("FR").unwrap(), Duration::days(1))
            .await
            .unwrap();
        let (key, values) = &reply.series[0];
        assert_eq!((key.source, values[0].value), ("rebase-entsoe", 30.0));
    }

    #[tokio::test]
    async fn mixed_cache_rebuilds_from_authorized_overlap_after_each_source_expires() {
        use std::sync::atomic::AtomicI64;
        let clock = Arc::new(AtomicI64::new(10));
        let store = Store::in_memory().await.unwrap();
        let mut service = collector_of(fake(Arc::default()), None, ENTSOE, store.clone());
        service.access = super::super::net::test_price_access(
            &[("entsoe", 20), ("rebase-entsoe", 40)],
            clock.clone(),
        );
        let spec = service
            .specs
            .iter()
            .find(|s| s.id.entity == "FR" && s.id.name == PRICE)
            .unwrap();
        let id = spec.id.clone();
        let now = Utc::now();
        let at = now - Duration::hours(2);
        let boundary = at + Duration::hours(1);
        let values = vec![
            (spec.key(true), vec![Value::new(at, boundary, 101.)]),
            (
                spec.key(false),
                vec![
                    Value::new(at, boundary, 202.),
                    Value::new(boundary, now, 303.),
                ],
            ),
        ];
        store.save(Answer::new("expiry-fixture", values), now).await;
        let service = service.restored().await;
        {
            let cache = service.current().await;
            let entry = &cache.entries[&id];
            assert_eq!(entry.sources, ["entsoe", "rebase-entsoe"]);
            assert_eq!(
                entry.values().iter().map(|v| v.value).collect::<Vec<_>>(),
                [101., 303.]
            );
        }
        clock.store(20, Ordering::SeqCst);
        {
            let cache = service.current().await;
            let entry = &cache.entries[&id];
            assert_eq!(entry.sources, ["rebase-entsoe"]);
            // Authorized overlap formerly hidden by direct price reappears.
            assert_eq!(
                entry.values().iter().map(|v| v.value).collect::<Vec<_>>(),
                [202., 303.]
            );
            assert!(entry.covered.is_none());
        }
        assert_eq!(
            service.past(at).await.unwrap().entries[&id].values()[0].value,
            202.
        );
        clock.store(40, Ordering::SeqCst);
        assert!(service.current().await.entries[&id].values().is_empty());
        assert_eq!(
            store
                .read(
                    Measure::DayAheadPrice,
                    &crate::store::Area::Zone("FR".into()),
                    at,
                    now
                )
                .await
                .unwrap()
                .len(),
            2
        );
    }

    #[tokio::test]
    async fn restarted_mixed_job_ignores_old_coverage_when_direct_grant_expires() {
        use std::sync::atomic::AtomicI64;
        let clock = Arc::new(AtomicI64::new(10));
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("expiry.sqlite");
        let store = Store::open(&db).await.unwrap();
        let mut service = collector_of(fake(Arc::default()), None, ENTSOE, store.clone());
        let access = || {
            super::super::net::test_price_access(
                &[
                    ("entsoe", 20),
                    ("rebase-entsoe", 40),
                    ("elprisetjustnu", 60),
                ],
                clock.clone(),
            )
        };
        service.access = access();
        let mixed = service
            .specs
            .iter()
            .find(|s| s.id.entity == "FR" && s.id.name == PRICE)
            .unwrap();
        let single = service
            .specs
            .iter()
            .find(|s| s.own == Some(Source::Elpriset))
            .unwrap();
        let (mixed_id, single_id) = (mixed.id.clone(), single.id.clone());
        let (mixed_job, single_job) = (mixed.job.clone(), single.job.clone());
        let now = Utc::now();
        let from = now - Duration::days(4);
        let back = now - Duration::hours(2);
        // Earlier direct collection established coverage; an authorized
        // fallback owns only the tail, and an unrelated single route owns its
        // own marker. A subsequent partial reply cannot clear the old DB
        // marker merely by omitting the new covered interval.
        let direct = Answer {
            covers: Some((from, now)),
            ..Answer::new(
                &mixed_job,
                vec![(mixed.key(true), vec![Value::new(from, now, 111.)])],
            )
        };
        store.save(direct, now).await;
        let partial = Answer {
            partial: true,
            ..Answer::new(
                &mixed_job,
                vec![(mixed.key(false), vec![Value::new(back, now, 222.)])],
            )
        };
        store.save(partial, now).await;
        store
            .save(
                Answer {
                    covers: Some((from, now)),
                    ..Answer::new(
                        &single_job,
                        vec![(single.key(false), vec![Value::new(from, now, 333.)])],
                    )
                },
                now,
            )
            .await;
        let service = service.restored().await;
        assert!(service.current().await.entries[&mixed_id].covered.is_some());
        assert!(
            service.current().await.entries[&single_id]
                .covered
                .is_some()
        );
        drop((service, store));
        clock.store(20, Ordering::SeqCst);
        let reopened = Store::open(&db).await.unwrap();
        // Physical DB still preserves previous values and coverage metadata.
        assert!(
            reopened
                .fetched(&mixed_job)
                .await
                .unwrap()
                .unwrap()
                .covered
                .is_some()
        );
        let mut service = collector_of(fake(Arc::default()), None, ENTSOE, reopened.clone());
        service.access = access();
        let service = service.restored().await;
        let mixed = service.specs.iter().find(|s| s.id == mixed_id).unwrap();
        let cache = service.current().await;
        let entry = &cache.entries[&mixed_id];
        assert_eq!(entry.sources, ["rebase-entsoe"]);
        assert_eq!(entry.values()[0].value, 222.);
        assert!(entry.covered.is_none());
        assert_eq!(entry.lookback(mixed, now), mixed.reach(now));
        assert!(cache.entries[&single_id].covered.is_some());
        assert_eq!(cache.entries[&single_id].values()[0].value, 333.);
        assert!(
            reopened
                .fetched(&single_job)
                .await
                .unwrap()
                .unwrap()
                .covered
                .is_some()
        );
        assert_eq!(
            reopened
                .read(mixed.measure, &mixed.area, from, now)
                .await
                .unwrap()
                .len(),
            2
        );
    }

    #[tokio::test]
    async fn direct_grant_expiring_during_extra_grid_fetch_does_not_retain_direct_or_complete_coverage()
     {
        use std::sync::atomic::AtomicI64;
        let clock = Arc::new(AtomicI64::new(10));
        let after = clock.clone();
        let fallback_calls = Arc::new(AtomicUsize::new(0));
        let seen = fallback_calls.clone();
        let original = with_platform(Arc::default());
        let fetch: Fetch = Arc::new(move |url: Url| {
            let grid = url.host_str() == Some(grid::HOST);
            let result = original(url);
            let after = after.clone();
            let seen = seen.clone();
            Box::pin(async move {
                let body = result.await;
                if grid {
                    seen.fetch_add(1, Ordering::SeqCst);
                    // The direct reply has arrived; the extra Grid fallback
                    // has delayed the final persistence boundary to expiry.
                    after.store(20, Ordering::SeqCst);
                }
                body
            })
        });
        let store = Store::in_memory().await.unwrap();
        let mut service = collector_of(fetch, None, ENTSOE, store.clone());
        service.access =
            super::super::net::test_price_access(&[("entsoe", 20), ("rebase-entsoe", 40)], clock);
        let spec = service
            .specs
            .iter()
            .find(|s| s.id.entity == "FR" && s.id.name == PRICE)
            .unwrap();
        let now = Utc::now();
        service
            .cache
            .lock()
            .await
            .entries
            .entry(spec.id.clone())
            .or_default()
            .requested = Some(now - Duration::hours(24));
        assert!(service.refresh(spec).await);
        assert_eq!(fallback_calls.load(Ordering::SeqCst), 1);
        let rows = store
            .read(
                spec.measure,
                &spec.area,
                now - Duration::days(7),
                now + Duration::days(2),
            )
            .await
            .unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].source, "rebase-entsoe");
        assert!(!rows[0].values.is_empty());
        assert!(
            store
                .fetched(&spec.job)
                .await
                .unwrap()
                .unwrap()
                .covered
                .is_none()
        );
        assert_eq!(
            service.current().await.entries[&spec.id].sources,
            ["rebase-entsoe"]
        );
    }

    #[tokio::test]
    async fn denied_price_is_never_fetched_or_restored_but_other_sources_remain() {
        let calls = Arc::new(std::sync::Mutex::new(Vec::new()));
        let seen = calls.clone();
        let other = fake(Arc::default());
        let fetch: Fetch = Arc::new(move |url: Url| {
            seen.lock().unwrap().push(url.to_string());
            other(url)
        });
        let store = Store::in_memory().await.unwrap();
        let collector = collector_of(fetch, None, Keys::default(), store.clone());
        let md = collector
            .specs
            .iter()
            .find(|s| s.provider == "opem")
            .unwrap();
        let key = md.key(false);
        let id = md.id.clone();
        let now = Utc::now();
        let end = now + Duration::hours(1);
        store
            .save(
                Answer::new("legacy", vec![(key, vec![Value::new(now, end, 98765.)])]),
                now,
            )
            .await;
        let collector = collector.restored().await;
        let md = collector.specs.iter().find(|s| s.id == id).unwrap();
        assert_eq!(
            collector.stored(md, now).await.unwrap().status(),
            Status::Unavailable
        );
        assert!(
            collector.past(now).await.unwrap().entries[&id]
                .values()
                .is_empty()
        );
        read_all(&collector).await;
        let cache = collector.current().await;
        assert!(cache.entries[&id].values().is_empty());
        assert_eq!(cache.entries[&id].status(), Status::Unavailable);
        assert!(
            !calls
                .lock()
                .unwrap()
                .iter()
                .any(|url| url.contains("opem.md") || url.contains("publicationtool.jao.eu"))
        );
        assert!(
            calls
                .lock()
                .unwrap()
                .iter()
                .any(|url| url.contains("grid.rebase.energy") && url.contains("provider=jao"))
        );
        assert!(
            calls
                .lock()
                .unwrap()
                .iter()
                .any(|url| url.contains("data.svk.se"))
        );
        assert_eq!(
            store
                .read(
                    Measure::DayAheadPrice,
                    &crate::store::Area::Zone("MD".into()),
                    now,
                    end
                )
                .await
                .unwrap()[0]
                .values[0]
                .value,
            98765.
        );
    }

    #[tokio::test]
    async fn one_read_gives_all_that_share_it() {
        let calls: Arc<std::sync::Mutex<Vec<String>>> = Arc::default();
        let (asked, other) = (calls.clone(), fake(Arc::default()));
        let fetch: Fetch = Arc::new(move |url: Url| {
            asked.lock().unwrap().push(url.to_string());
            other(url)
        });
        let count = |part: &str| {
            let calls = calls.lock().unwrap();
            calls.iter().filter(|url| url.contains(part)).count()
        };
        let service = service(fetch).await;
        read_all(&service).await;
        assert_eq!(count("data.svk.se"), 1);
        assert_eq!(count("publicationtool.jao.eu"), 0);
        assert_eq!(count("statistikdatabasen.scb.se"), 1);
        // Without a key.
        assert_eq!(count("data.fingrid.fi"), 0);
        let cache = service.cache.lock().await;
        let read =
            |s: &&Spec| s.own == Some(Source::Svk) && !cache.entries[&s.id].values().is_empty();
        assert_eq!(service.specs.iter().filter(read).count(), 14);
        let progress = service.progress(&cache);
        assert_eq!((progress.read, progress.failed), (progress.total, 0));
        assert!(progress.total < service.specs.len());
    }

    #[tokio::test]
    async fn sweden_goes_before_the_rest_after_a_stop() {
        let service = service(fake(Arc::default())).await;
        read_all(&service).await;
        // The others have waited longer.
        let mut cache = service.cache.lock().await;
        let now = Utc::now();
        for spec in &service.specs {
            let entry = cache.entries.get_mut(&spec.id).unwrap();
            entry.due = Some(now - Duration::hours(if spec.first { 1 } else { 2 }));
        }
        let mut order = Vec::new();
        while let Some(spec) = service.due(&cache, now) {
            order.push(spec.first);
            cache.entries.get_mut(&spec.id).unwrap().reading = true;
        }
        assert!(order[0] && order.is_sorted_by(|a, b| a >= b));
    }

    #[tokio::test]
    async fn more_is_read_only_after_a_stop() {
        let limits: Arc<std::sync::Mutex<Vec<String>>> = Arc::default();
        let (asked, other) = (limits.clone(), fake(Arc::default()));
        let fetch: Fetch = Arc::new(move |url: Url| {
            let limit = url.query_pairs().find(|(k, _)| k == "limit").unwrap().1;
            asked.lock().unwrap().push(limit.into_owned());
            other(url)
        });
        let service = service(fetch).await;
        let mut specs = service.specs.iter();
        let svk = specs.find(|s| s.own == Some(Source::Svk)).unwrap();
        for stopped in [0, 0, 24] {
            service.store.age(Duration::hours(stopped)).await;
            let entry = service.stored(svk, Utc::now()).await.unwrap();
            let mut cache = service.cache.lock().await;
            cache.entries.insert(svk.id.clone(), entry);
            drop(cache);
            service.refresh(svk).await;
        }
        assert_eq!(*limits.lock().unwrap(), ["10000", "1000", "10000"]);
    }

    #[tokio::test]
    async fn a_missing_history_is_not_taken_as_read() {
        let mut service = service(fake(Arc::default())).await;
        service.exchanges.elma = None;
        let mut specs = service.specs.iter();
        let iceland = specs.find(|s| s.provider == "elma").unwrap();
        service.refresh(iceland).await;
        let tried = service.cache.lock().await.entries[&iceland.id].tried;
        assert!(tried.is_some());
        service.exchanges.elma = Some(super::super::elma::fake_call());
        let iceland = service.specs.iter().find(|s| s.provider == "elma").unwrap();
        // Once a day only: not now, although it would answer.
        service.refresh(iceland).await;
        {
            let mut cache = service.cache.lock().await;
            let entry = cache.entries.get_mut(&iceland.id).unwrap();
            assert!(!entry.values().is_empty() && entry.covered.is_none());
            assert_eq!(entry.tried, tried);
            entry.tried = tried.map(|t| t - Duration::days(1));
        }
        service.refresh(iceland).await;
        let entry = &service.cache.lock().await.entries[&iceland.id];
        assert!(entry.covered.is_some() && entry.tried.is_none());
    }

    #[tokio::test]
    async fn the_second_price_is_asked_for_only_what_the_first_lacks() {
        let calls = Arc::new(AtomicUsize::new(0));
        let service = service(fake(calls.clone())).await;
        let mut specs = service.specs.iter();
        let second = specs.find(|s| s.own == Some(Source::Elpriset)).unwrap();
        let day = |days| {
            let today = Utc::now().with_timezone(&chrono_tz::Europe::Stockholm);
            super::super::net::midnight(today.date_naive() + Duration::days(days))
        };
        let mut first = Entry {
            values: Some(vec![Value::new(day(-1), day(2), 1.0)]),
            ..Entry::default()
        };
        let id = SeriesId {
            entity: second.id.entity.clone(),
            name: PRICE.to_owned(),
        };
        let mut cache = service.cache.lock().await;
        cache.entries.insert(id.clone(), first);
        drop(cache);
        service.refresh(second).await;
        assert_eq!(calls.load(Ordering::SeqCst), 0);
        let mut cache = service.cache.lock().await;
        let entry = &cache.entries[&second.id];
        assert!(entry.answered() && !entry.failed && entry.due.unwrap() > Utc::now());
        // Today is missing.
        first = Entry {
            values: Some(vec![
                Value::new(day(-1), day(0), 1.0),
                Value::new(day(1), day(2), 1.0),
            ]),
            ..Entry::default()
        };
        cache.entries.insert(id, first);
        drop(cache);
        service.refresh(second).await;
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        assert_eq!(
            service.cache.lock().await.entries[&second.id].values()[0].value,
            42.0
        );
    }
}
