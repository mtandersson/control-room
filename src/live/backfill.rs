//! Bounded, owner-only historical interval reads. Every attempted chunk has a
//! separate persisted job; data is inserted only into gaps in that source's
//! existing intervals. Completion of a request is not total system coverage.
use super::catalog::{CATALOG, PRICE};
use super::collect::{Collector, allowed};
use super::gb;
use super::grid;
use super::net::Fetch;
use super::origins::{Kind, Origin, origins};
use super::power::Power;
use super::series::{FLOW, Group, Keys, Spec};
use crate::rights::private_live::can_cache_live;
use crate::store::{Answer, Fetched, Key, Store, Value};
use chrono::{DateTime, Duration, NaiveDate, Utc};
use std::collections::BTreeMap;
use std::ffi::OsString;
use std::sync::atomic::{AtomicBool, Ordering};

mod gaps;
pub(super) mod progress;
use gaps::{local_gap, scalar_complete};

pub(super) const HISTORY_DAYS: &str = "CONTROL_ROOM_HISTORY_DAYS";
pub(super) const FLOW_DAYS: &str = "CONTROL_ROOM_HISTORY_FLOW_DAYS";

// Gap repair shares the existing history reservation, never a new network
// worker. It may inspect at most this many local chunks per opportunity.
const LOCAL_CHECKS: usize = 8;
const CANDIDATE_CHECKS: usize = 256;
const RECENT_DAYS: i64 = 7;
const REPAIR_PREFIX: &str = "backfill/repair/";
const REPAIR_RETRY: Duration = Duration::days(7);
const EMPTY_RETRY: Duration = Duration::days(30);
const FAILED_RETRY: Duration = Duration::days(7);
// Some sources publish a whole previous local day late. Audit only older
// completed UTC days; normal rolling/bulk collection still handles the recent
// window. This is a conservative repair eligibility rule, not a promise of
// source completeness.
const PUBLICATION_GRACE: Duration = Duration::days(2);

#[derive(Clone, Copy)]
pub(super) struct Config {
    days: i64,
    flow_days: i64,
}
impl Config {
    pub fn from_values(
        days: Option<OsString>,
        flows: Option<OsString>,
    ) -> Result<Self, &'static str> {
        fn bounded(
            name: &'static str,
            value: Option<OsString>,
            default: i64,
            cap: i64,
        ) -> Result<i64, &'static str> {
            value.map_or(Ok(default), |text| {
                text.to_str()
                    .and_then(|v| v.parse::<i64>().ok())
                    .filter(|&n| (0..=cap).contains(&n))
                    .ok_or(name)
            })
        }
        Ok(Self {
            days: bounded(HISTORY_DAYS, days, 400, 730)?,
            flow_days: bounded(FLOW_DAYS, flows, 400, 400)?,
        })
    }
    pub(super) fn from_limits(days: i64, flow_days: i64) -> Self {
        Self { days, flow_days }
    }
    pub fn days(self) -> i64 {
        self.days
    }
    pub fn flow_days(self) -> i64 {
        self.flow_days
    }
    pub fn enabled(self) -> bool {
        self.days > 0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Range {
    pub from: DateTime<Utc>,
    pub to: DateTime<Utc>,
}

/// Whole UTC delivery days, never forecasts. Absolute chunk boundaries keep
/// existing progress keys stable; an incomplete oldest block is included.
fn ranges(today: NaiveDate, days: i64, block_days: i64) -> Vec<Range> {
    if days == 0 {
        return Vec::new();
    }
    let day = today
        .and_hms_opt(0, 0, 0)
        .unwrap()
        .and_utc()
        .timestamp()
        .div_euclid(86400);
    let first = (day - days).div_euclid(block_days) * block_days;
    let at = |d| DateTime::from_timestamp(d * 86400, 0).unwrap();
    (first..day)
        .step_by(block_days as usize)
        .map(|from| Range {
            from: at(from),
            to: at((from + block_days).min(day)),
        })
        .collect()
}

#[derive(Clone, Copy)]
enum ReadAt {
    Power {
        zone: &'static str,
        entity: &'static str,
        origin: &'static Origin,
    },
    Grid {
        index: usize,
        direct: bool,
    },
    BritishFlow {
        index: usize,
    },
}

struct Work {
    read: ReadAt,
    job: String,
    range: Range,
}

impl Work {
    fn repair_job(&self) -> String {
        format!("{REPAIR_PREFIX}{}", self.job)
    }

    fn repair(&self, range: Range) -> Self {
        Self {
            job: self.repair_job(),
            read: self.read,
            range,
        }
    }

    fn allowed(&self, collector: &Collector) -> bool {
        self.allowed_for(&collector.specs)
    }

    fn allowed_for(&self, specs: &[Spec]) -> bool {
        match self.read {
            ReadAt::Power { origin, .. } => {
                super::power::allowed(origin.source, origin.rights).is_some()
            }
            ReadAt::Grid { index, direct } => {
                let spec = &specs[index];
                allowed(spec.source(direct), spec.group.rights()).is_some()
            }
            ReadAt::BritishFlow { index } => {
                let spec = &specs[index];
                allowed(spec.source(false), spec.group.rights()).is_some()
            }
        }
    }

    fn scalar_key(&self, collector: &Collector) -> Option<Key> {
        match self.read {
            ReadAt::Grid { index, direct } => Some(collector.specs[index].key(direct)),
            ReadAt::BritishFlow { index } => Some(collector.specs[index].key(false)),
            ReadAt::Power { .. } => None,
        }
    }
}

fn work(job: &str, read: ReadAt, range: Range) -> Work {
    Work {
        read,
        range,
        job: format!(
            "backfill/{job}/{}/{}",
            range.from.date_naive(),
            range.to.date_naive()
        ),
    }
}

/// Only the existing range-addressable readers, not every available listing.
/// National exchanges with uncertain bulk limits continue their current
/// source-specific collection policy. British native flows have their own route.
fn map_mode(spec: &Spec, keys: Keys, index: usize) -> Option<ReadAt> {
    if spec.own.is_some() {
        return None;
    }
    match (spec.group, spec.provider, spec.id.name.as_str()) {
        (Group::Price, "entsoe", PRICE) if !spec.direct_only || keys.entsoe => Some(ReadAt::Grid {
            index,
            direct: spec.direct_only,
        }),
        (Group::Flow, "entsoe", FLOW) if !spec.direct_only => Some(ReadAt::Grid {
            index,
            direct: false,
        }),
        (Group::Flow, "elexon", gb::FLOW) => Some(ReadAt::BritishFlow { index }),
        _ => None,
    }
}

fn plan(collector: &Collector, config: Config, today: NaiveDate) -> Vec<Work> {
    plan_specs(&collector.specs, collector.keys, config, today)
}

fn plan_specs(specs: &[Spec], keys: Keys, config: Config, today: NaiveDate) -> Vec<Work> {
    let mut jobs = Vec::new();
    if !config.enabled() {
        return jobs;
    }
    // Real Elexon data is five-minute and includes publication rows. Bound
    // the response to a single day; other power sources use one week.
    for zone in &CATALOG.zones {
        if zone.off_grid {
            continue;
        }
        for origin in origins(&zone.id).iter().filter(|o| o.kind != Kind::Settled) {
            let block = if origin.provider == "elexon" { 1 } else { 7 };
            let id = origin.job(&zone.id);
            for range in ranges(today, config.days, block) {
                jobs.push(work(
                    &id,
                    ReadAt::Power {
                        zone: &zone.id,
                        entity: &zone.entity,
                        origin,
                    },
                    range,
                ));
            }
        }
    }
    for (index, spec) in specs.iter().enumerate() {
        let Some(read) = map_mode(spec, keys, index) else {
            continue;
        };
        let (days, block) = match spec.group {
            Group::Flow => (
                config.flow_days,
                if spec.provider == "elexon" { 1 } else { 7 },
            ),
            _ => (config.days, 28),
        };
        let direct = matches!(read, ReadAt::Grid { direct: true, .. });
        let job = format!("map/{}/{}/{}", spec.source(direct), spec.job, spec.id.name);
        jobs.extend(
            ranges(today, days, block)
                .into_iter()
                .map(|range| work(&job, read, range)),
        );
    }
    // Give all zones and measures the newer windows before deep history.
    jobs.sort_by(order);
    jobs
}

/// FUELINST is queried by publication time, not delivery time. Allow one
/// hour of later publications for a one-day delivery chunk. Never query the
/// future; the storage filter still uses the original delivery bounds.
pub(super) fn fuelinst_publication_end(to: DateTime<Utc>, now: DateTime<Utc>) -> DateTime<Utc> {
    (to + Duration::hours(1)).min(now)
}

fn order(a: &Work, b: &Work) -> std::cmp::Ordering {
    b.range.to.cmp(&a.range.to).then(a.job.cmp(&b.job))
}

/// True duration coverage; overlaps don't fill gaps, measured zero counts.
fn seconds(values: &[Value], range: Range) -> i64 {
    let mut ordered: Vec<_> = values
        .iter()
        .map(|p| (p.start.max(range.from), p.end.min(range.to)))
        .filter(|(a, b)| a < b)
        .collect();
    ordered.sort_unstable();
    let mut until = range.from;
    let mut covered = 0;
    for (start, end) in ordered {
        covered += (end - start.max(until)).num_seconds().max(0);
        until = until.max(end);
    }
    covered
}

/// Partial transport result and the exact observed series, before gap-only storage.
type ChunkAnswer = (bool, Vec<(Key, Vec<Value>)>);

pub(super) async fn save(store: &Store, job: &str, range: Range, answer: Option<ChunkAnswer>) {
    let now = Utc::now();
    if !can_cache_live() || store.is_read_only() {
        return;
    }
    let Some((partial, mut series)) = answer else {
        return store.save_failure(job, now).await;
    };
    let received = series.len();
    series.retain(|(key, _)| super::net::stored_allowed(key.measure.name(), key.source, &key.area));
    if received != 0 && series.is_empty() {
        return;
    }
    let partial = partial || received != series.len();
    for (_, values) in &mut series {
        // Ignore the source's extra surrounding values: never cut an
        // interval to fit a range, or store a current/forecast value here.
        values.retain(|p| p.start >= range.from && p.end <= range.to && p.start < p.end);
    }
    let nonempty = series.iter().any(|(_, v)| !v.is_empty());
    let full = !partial
        && nonempty
        && series
            .iter()
            .all(|(_, v)| seconds(v, range) == (range.to - range.from).num_seconds());
    let answer = Answer {
        partial: partial || nonempty && !full,
        covers: full.then_some((range.from, range.to)),
        ..Answer::new(job, series)
    };
    store.fill_gaps(answer, now).await;
}

/// A full reply need not be reread in bulk. Gaps and errors have long backoff,
/// and an empty answer is not proof of coverage. All are visible via stored
/// data and separate fetch markers, never as fabricated measurements.
fn due(state: Option<Fetched>, now: DateTime<Utc>) -> bool {
    match state {
        Some(s) if !s.failed && s.covered.is_some() => false,
        Some(s) if s.failed => Fetched::due(Some(s), now, FAILED_RETRY, FAILED_RETRY),
        other => Fetched::due(other, now, EMPTY_RETRY, FAILED_RETRY),
    }
}

fn old_enough(range: Range, now: DateTime<Utc>) -> bool {
    let cutoff = (now - PUBLICATION_GRACE)
        .date_naive()
        .and_hms_opt(0, 0, 0)
        .unwrap()
        .and_utc();
    range.to <= cutoff
}

/// Absolute chunks that overlap the trailing seven completed UTC days.
/// Keep their original identities and native delivery bounds (a weekly/monthly
/// chunk can begin earlier than the window). No separate duplicate recent job.
fn is_recent(end: NaiveDate, today: NaiveDate) -> bool {
    end > today - Duration::days(RECENT_DAYS) && end <= today
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Lane {
    Recent,
    Deep,
    Audit,
}

// Half of historical opportunities prioritise recent chunks, one sixth
// reserves deep collection and the existing one third remains for repair.
// This is within the existing worker history reservation, not a new allowance.
const TURNS: [Lane; 6] = [
    Lane::Recent,
    Lane::Deep,
    Lane::Audit,
    Lane::Recent,
    Lane::Recent,
    Lane::Audit,
];

fn attempt_lane(key: &str, state: Fetched) -> Option<(NaiveDate, &str, Lane)> {
    let (repair, original) = key
        .strip_prefix(REPAIR_PREFIX)
        .map_or((false, key), |key| (true, key));
    let end = original.rsplit_once('/')?.1.parse::<NaiveDate>().ok()?;
    if repair {
        return Some((end, original, Lane::Audit));
    }
    let today = state.attempted.date_naive();
    if end > today {
        return None;
    }
    // Classify at the durable attempt's date, NOT today's partition. A recent
    // marker aging out must not steal the deep lane's resume position. The
    // completion timestamp may cross UTC midnight: for resume only, treat
    // the ambiguous exact cutoff day as recent. An actual deep attempt on
    // that boundary can then be scanned again after restart, but its original
    // durable cooldown still prevents a duplicate network request.
    Some((
        end,
        original,
        if end >= today - Duration::days(RECENT_DAYS) {
            Lane::Recent
        } else {
            Lane::Deep
        },
    ))
}

fn resume_cursor(
    jobs: &[Work],
    next: Option<&Work>,
    states: &BTreeMap<String, Fetched>,
    lane: Lane,
) -> usize {
    if jobs.is_empty() {
        return 0;
    }
    if let Some(next) = next {
        return jobs.partition_point(|job| order(job, next).is_lt()) % jobs.len();
    }
    states
        .iter()
        .filter_map(|(key, state)| {
            let (end, original, attempted_lane) = attempt_lane(key, *state)?;
            (attempted_lane == lane).then_some((state.attempted, end, original))
        })
        .max()
        .map_or(0, |(_, end, key)| {
            jobs.partition_point(|job| {
                end.cmp(&job.range.to.date_naive())
                    .then(job.job.as_str().cmp(key))
                    .is_le()
            }) % jobs.len()
        })
}

/// A transport whose result can no longer be accepted still used this
/// opportunity. Do not start a second chunk after a foreground race or
/// expired grant, and do not write an observation or cool-down marker.
pub(super) fn discard_after_read(deferred: &AtomicBool, foreground: usize, allowed: bool) -> bool {
    if deferred.load(Ordering::Relaxed) || foreground != 0 || !allowed {
        deferred.store(true, Ordering::Relaxed);
        true
    } else {
        false
    }
}

/// Shared local inspection budget for an entire historical opportunity. A lane
/// which did not use a network turn can fall back without exceeding the bounds.
struct Budget {
    candidates: usize,
    local: usize,
}
impl Default for Budget {
    fn default() -> Self {
        Self {
            candidates: CANDIDATE_CHECKS,
            local: LOCAL_CHECKS,
        }
    }
}
impl Budget {
    fn available(&self) -> bool {
        self.candidates > 0 && self.local > 0
    }
    fn candidate(&mut self) -> bool {
        if !self.available() {
            return false;
        }
        self.candidates -= 1;
        true
    }
    fn local(&mut self) {
        self.local -= 1;
    }
}

pub(super) struct Backfill {
    config: Config,
    fetch: Fetch,
    store: Store,
    day: Option<NaiveDate>,
    jobs: Vec<Work>,
    states: BTreeMap<String, Fetched>,
    recent_len: usize,
    recent_cursor: usize,
    cursor: usize,
    audit_cursor: usize,
    turn: usize,
}

impl Backfill {
    pub fn new(config: Config, fetch: Fetch, store: Store) -> Self {
        Self {
            config,
            fetch,
            store,
            day: None,
            jobs: Vec::new(),
            states: BTreeMap::new(),
            recent_len: 0,
            recent_cursor: 0,
            cursor: 0,
            audit_cursor: 0,
            turn: 0,
        }
    }

    fn replace_plan(&mut self, jobs: Vec<Work>, day: NaiveDate) {
        let recent_len = jobs.partition_point(|job| is_recent(job.range.to.date_naive(), day));
        let next_recent = self
            .jobs
            .get(self.recent_cursor)
            .filter(|_| self.recent_cursor < self.recent_len);
        let next_deep = self
            .jobs
            .get(self.cursor)
            .filter(|_| self.cursor >= self.recent_len);
        self.recent_cursor =
            resume_cursor(&jobs[..recent_len], next_recent, &self.states, Lane::Recent);
        self.cursor =
            recent_len + resume_cursor(&jobs[recent_len..], next_deep, &self.states, Lane::Deep);
        self.audit_cursor = resume_cursor(
            &jobs,
            self.jobs.get(self.audit_cursor),
            &self.states,
            Lane::Audit,
        );
        if self.day.is_none() {
            // Repeated restarts after a recent attempt should not always skip
            // the reserved deep turn. A marker is an attempt, not completeness.
            let last = self
                .states
                .iter()
                .filter_map(|(key, state)| {
                    let (_, original, lane) = attempt_lane(key, *state)?;
                    Some((state.attempted, original, lane))
                })
                .max_by_key(|(at, key, _)| (*at, *key))
                .map(|(_, _, lane)| lane);
            self.turn = match last {
                Some(Lane::Recent) => 1, // deep next
                Some(Lane::Deep) => 2,   // audit next
                _ => 0,
            };
        }
        self.recent_len = recent_len;
        self.jobs = jobs;
        self.day = Some(day);
    }

    /// A repair marker has its own cooldown so that changing hole boundaries
    /// or a source returning no rows cannot trigger more reads after restart.
    fn last_repair(&self, task: &Work) -> Option<Fetched> {
        self.states.get(&task.repair_job()).copied()
    }

    fn repair_due(&self, task: &Work, now: DateTime<Utc>) -> bool {
        Fetched::due(self.last_repair(task), now, REPAIR_RETRY, REPAIR_RETRY)
    }

    // Alternate a targeted repair with the normal bulk retry so that
    // possible unseen types/edge gaps cannot be starved by an interior hole
    // that the source never fills.
    fn prefer_repair(&self, task: &Work, state: Fetched, now: DateTime<Utc>) -> bool {
        state.succeeded.is_some()
            && old_enough(task.range, now)
            && self
                .last_repair(task)
                .is_none_or(|last| last.attempted <= state.attempted)
    }

    async fn audit(
        &mut self,
        collector: &Collector,
        reader: &Power,
        deferred: &AtomicBool,
        now: DateTime<Utc>,
        budget: &mut Budget,
    ) -> Result<bool, sqlx::Error> {
        for _ in 0..self.jobs.len() {
            if !budget.candidate() {
                break;
            }
            let task = &self.jobs[self.audit_cursor];
            self.audit_cursor = (self.audit_cursor + 1) % self.jobs.len();
            // Focus the extra local audit on completed chunks that the
            // ordinary sweep would otherwise never revisit.
            let Some(state) = self.states.get(&task.job).copied() else {
                continue;
            };
            if !old_enough(task.range, now)
                || state.succeeded.is_none()
                || state.failed
                || state.covered.is_none()
                || !self.repair_due(task, now)
                || !Fetched::due(Some(state), now, REPAIR_RETRY, REPAIR_RETRY)
                || !task.allowed(collector)
            {
                continue;
            }
            // Foreground work need not wait for a local diagnostic either.
            if *reader.foreground_interest().borrow() != 0 {
                deferred.store(true, Ordering::Relaxed);
                return Ok(false);
            }
            budget.local();
            if let Some(gap) = local_gap(&self.store, collector, task, state).await? {
                let repair = task.repair(gap);
                if self.read_task(collector, reader, &repair, deferred).await? {
                    if let Some(state) = self.store.fetched(&repair.job).await? {
                        self.states.insert(repair.job, state);
                    }
                    return Ok(true);
                }
                if deferred.load(Ordering::Relaxed) {
                    return Ok(false);
                }
            }
        }
        Ok(false)
    }

    async fn read_task(
        &self,
        collector: &Collector,
        reader: &Power,
        task: &Work,
        deferred: &AtomicBool,
    ) -> Result<bool, sqlx::Error> {
        if !task.allowed(collector) {
            return Ok(false);
        }
        match task.read {
            ReadAt::Power {
                zone,
                entity,
                origin,
            } => {
                reader
                    .historical_origin(entity, zone, origin, &task.job, task.range, deferred)
                    .await
            }
            ReadAt::Grid { index, .. } | ReadAt::BritishFlow { index } => Ok(self
                .map(collector, reader, task, &collector.specs[index], deferred)
                .await),
        }
    }

    /// At most one network chunk per step. A boot/day change reconstructs
    /// progress from SQLite once, instead of iterating finished network reads.
    pub async fn step(
        &mut self,
        collector: &Collector,
        reader: &Power,
        deferred: &AtomicBool,
    ) -> Result<bool, sqlx::Error> {
        self.step_at(collector, reader, deferred, Utc::now()).await
    }

    async fn step_at(
        &mut self,
        collector: &Collector,
        reader: &Power,
        deferred: &AtomicBool,
        now: DateTime<Utc>,
    ) -> Result<bool, sqlx::Error> {
        deferred.store(false, Ordering::Relaxed);
        if self.store.is_read_only() || !can_cache_live() || !self.config.enabled() {
            return Ok(false);
        }
        if self.day != Some(now.date_naive()) {
            self.states = self.store.backfill_states().await?;
            self.replace_plan(
                plan(collector, self.config, now.date_naive()),
                now.date_naive(),
            );
        }
        let primary = TURNS[self.turn];
        self.turn = (self.turn + 1) % TURNS.len();
        let lanes: &[Lane] = match primary {
            Lane::Recent => &[Lane::Recent, Lane::Deep],
            Lane::Deep => &[Lane::Deep, Lane::Recent],
            Lane::Audit => &[Lane::Audit, Lane::Recent, Lane::Deep],
        };
        let mut remaining = Budget::default();
        for (index, &lane) in lanes.iter().enumerate() {
            // Hold back part of the same total budget for a possible fallback.
            // A large idle audit must not spend all of a historical turn just
            // scanning old markers before trying the recent lane.
            let left = lanes.len() - index;
            let cap = Budget {
                candidates: remaining.candidates / left,
                local: remaining.local / left,
            };
            let mut budget = Budget {
                candidates: cap.candidates,
                local: cap.local,
            };
            let did_read = if lane == Lane::Audit {
                self.audit(collector, reader, deferred, now, &mut budget)
                    .await?
            } else {
                self.sweep(collector, reader, deferred, now, lane, &mut budget)
                    .await?
            };
            remaining.candidates -= cap.candidates - budget.candidates;
            remaining.local -= cap.local - budget.local;
            if did_read || deferred.load(Ordering::Relaxed) {
                return Ok(did_read);
            }
        }
        Ok(false)
    }

    /// Advance only this lane. Original bulk/repair markers and rules are
    /// shared, so crossing the recent cutoff cannot create a duplicate job.
    async fn sweep(
        &mut self,
        collector: &Collector,
        reader: &Power,
        deferred: &AtomicBool,
        now: DateTime<Utc>,
        lane: Lane,
        budget: &mut Budget,
    ) -> Result<bool, sqlx::Error> {
        let (start, end) = match lane {
            Lane::Recent => (0, self.recent_len),
            Lane::Deep => (self.recent_len, self.jobs.len()),
            Lane::Audit => unreachable!("audit has its own cursor"),
        };
        for _ in start..end {
            if !budget.candidate() {
                break;
            }
            let cursor = if lane == Lane::Recent {
                &mut self.recent_cursor
            } else {
                &mut self.cursor
            };
            let task = &self.jobs[*cursor];
            *cursor = start + (*cursor + 1 - start) % (end - start);
            let state = self.states.get(&task.job).copied();
            if !due(state, now) || !self.repair_due(task, now) || !task.allowed(collector) {
                continue;
            }
            if *reader.foreground_interest().borrow() != 0 {
                deferred.store(true, Ordering::Relaxed);
                return Ok(false);
            }
            if let Some(key) = task.scalar_key(collector) {
                budget.local();
                // The live/selected collectors may already have populated
                // the entire exact series. No bulk read or fake fetch mark.
                if scalar_complete(&self.store, &key, task.range).await? {
                    continue;
                }
            }
            let mut repair = None;
            if let Some(state) = state.filter(|&s| self.prefer_repair(task, s, now)) {
                if task.scalar_key(collector).is_none() {
                    budget.local();
                }
                repair = local_gap(&self.store, collector, task, state)
                    .await?
                    .map(|gap| task.repair(gap));
            }
            let read = repair.as_ref().unwrap_or(task);
            if self.read_task(collector, reader, read, deferred).await? {
                if let Some(state) = self.store.fetched(&read.job).await? {
                    self.states.insert(read.job.clone(), state);
                }
                return Ok(true);
            }
            if deferred.load(Ordering::Relaxed) {
                return Ok(false);
            }
        }
        Ok(false)
    }

    async fn map(
        &self,
        collector: &Collector,
        reader: &Power,
        task: &Work,
        spec: &Spec,
        deferred: &AtomicBool,
    ) -> bool {
        let direct = matches!(task.read, ReadAt::Grid { direct: true, .. });
        let british = matches!(task.read, ReadAt::BritishFlow { .. });
        deferred.store(false, Ordering::Relaxed);
        let mut foreground = reader.foreground_interest();
        if *foreground.borrow() != 0 {
            deferred.store(true, Ordering::Relaxed);
            return false;
        }
        let range = task.range;
        let read = async {
            if british {
                let publication_end = fuelinst_publication_end(range.to, Utc::now());
                return gb::flow(
                    &self.fetch,
                    &spec.id.entity,
                    publication_end - range.from,
                    publication_end,
                )
                .await
                .map(|p| p.into_iter().map(|(a, b, v)| Value::new(a, b, v)).collect());
            }
            if direct {
                return collector
                    .read_entsoe(spec, spec.direct.as_ref()?, range.from, range.to)
                    .await;
            }
            grid::values(
                &self.fetch,
                grid::Wanted {
                    entity: &spec.id.entity,
                    name: &spec.id.name,
                    provider: spec.provider,
                    unit: spec.unit,
                },
                range.from,
                range.to,
            )
            .await
        };
        let values = tokio::select! {
            biased;
            _ = foreground.wait_for(|count| *count != 0) => { deferred.store(true,Ordering::Relaxed); return false; },
            result = read => result,
        };
        if discard_after_read(
            deferred,
            *foreground.borrow(),
            allowed(spec.source(direct), spec.group.rights()).is_some(),
        ) {
            return false;
        }
        save(
            &self.store,
            &task.job,
            range,
            values.map(|v| (false, vec![(spec.key(direct), v)])),
        )
        .await;
        true
    }
}

#[cfg(test)]
mod recent_tests;
#[cfg(test)]
mod repair_tests;

#[cfg(test)]
mod tests {
    use super::super::{grid, net, series};
    use super::*;
    use crate::store::{Area, Measure};
    use std::sync::Arc;
    use std::sync::atomic::AtomicUsize;

    pub(super) fn at(hour: i64) -> DateTime<Utc> {
        "2026-01-05T00:00:00Z".parse::<DateTime<Utc>>().unwrap() + Duration::hours(hour)
    }
    pub(super) fn value(a: i64, b: i64, mw: f64) -> Value {
        Value::new(at(a), at(b), mw)
    }
    fn load() -> Key {
        Key {
            measure: Measure::Load,
            area: Area::Zone("FR".into()),
            variant: String::new(),
            source: "rebase-entsoe",
            unit: "MW",
        }
    }
    pub(super) async fn collector(store: Store, keys: Keys) -> Collector {
        Collector::new(
            net::no_fetch(),
            Default::default(),
            keys,
            false,
            Arc::new(grid::Pace::new(false)),
            store,
        )
    }

    #[test]
    fn config_and_absolute_chunks_are_bounded_and_stable_across_restart() {
        let c = Config::from_values(None, None).unwrap();
        assert_eq!((c.days, c.flow_days), (400, 400));
        assert!(
            !Config::from_values(Some("0".into()), None)
                .unwrap()
                .enabled()
        );
        for v in ["-1", "731", "bad"] {
            assert!(Config::from_values(Some(v.into()), None).is_err());
        }
        for days in [0, 30, 90, 400] {
            let config = Config::from_values(None, Some(days.to_string().into())).unwrap();
            assert_eq!(config.flow_days(), days);
        }
        assert!(Config::from_values(None, Some("401".into())).is_err());
        let today = at(0).date_naive();
        let a = ranges(today, 400, 7);
        let b = ranges(today + Duration::days(1), 400, 7);
        assert!(a.len() >= 57 && a.len() <= 59);
        assert!(a.windows(2).all(|p| p[0].to == p[1].from));
        assert!(a.iter().all(|p| p.to - p.from <= Duration::days(7)));
        assert_eq!(a.last().unwrap().to, at(0));
        assert!(
            a.iter()
                .skip(1)
                .take(a.len() - 2)
                .all(|range| b.contains(range))
        );
        assert!(ranges(today, 0, 7).is_empty());
    }

    #[tokio::test]
    async fn plans_only_existing_bounded_routes_and_every_eligible_power_zone() {
        let store = Store::in_memory().await.unwrap();
        let map = collector(
            store,
            series::Keys {
                entsoe: true,
                ..Default::default()
            },
        )
        .await;
        let history = plan(
            &map,
            Config {
                days: 28,
                flow_days: 7,
            },
            at(0).date_naive(),
        );
        let powers: std::collections::BTreeSet<_> = history
            .iter()
            .filter_map(|task| match task.read {
                ReadAt::Power { zone, .. } => Some(zone),
                _ => None,
            })
            .collect();
        assert_eq!(powers.len(), 51);
        assert!(!powers.contains("IS") && !powers.contains("MT"));
        for task in &history {
            match task.read {
                ReadAt::Grid { index, direct } => {
                    let spec = &map.specs[index];
                    assert_eq!(spec.provider, "entsoe");
                    assert!(matches!(spec.group, Group::Price | Group::Flow));
                    assert_eq!(direct, spec.direct_only);
                }
                ReadAt::BritishFlow { index } => {
                    assert_eq!(map.specs[index].provider, "elexon");
                    assert!(task.range.to - task.range.from <= Duration::days(1));
                }
                ReadAt::Power { origin, .. } => assert!(origin.kind != Kind::Settled),
            }
        }
        let ids: std::collections::BTreeSet<_> = history.iter().map(|t| t.job.as_str()).collect();
        assert_eq!(ids.len(), history.len());
        assert!(history.windows(2).all(|p| p[0].range.to >= p[1].range.to));
        assert!(
            history
                .iter()
                .any(|t| matches!(t.read, ReadAt::Grid { direct: true, .. }))
        );
    }

    #[tokio::test]
    async fn fill_only_is_atomic_with_progress_and_never_replaces_existing_intervals() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("history.sqlite");
        let range = Range {
            from: at(0),
            to: at(4),
        };
        let key = load();
        {
            let store = Store::open(&db).await.unwrap();
            store
                .save(
                    Answer::new("live", vec![(key.clone(), vec![value(0, 2, 100.)])]),
                    Utc::now(),
                )
                .await;
            // Conflicting higher-resolution values overlap the older 2h
            // reading; fill the real gap and preserve the measured zero.
            save(
                &store,
                "backfill/test/full",
                range,
                Some((
                    false,
                    vec![(
                        key.clone(),
                        vec![
                            value(-1, 0, 999.),
                            value(0, 1, 1.),
                            value(1, 2, 2.),
                            value(2, 3, 0.),
                            value(3, 4, 4.),
                            value(4, 5, 999.),
                        ],
                    )],
                )),
            )
            .await;
            let stored = store
                .read(Measure::Load, &key.area, range.from, range.to)
                .await
                .unwrap();
            assert_eq!(
                stored[0].values,
                vec![value(0, 2, 100.), value(2, 3, 0.), value(3, 4, 4.)]
            );
            assert_eq!(seconds(&stored[0].values, range), 4 * 3600);
            let empty = Range {
                from: at(5),
                to: at(7),
            };
            save(
                &store,
                "backfill/test/empty",
                empty,
                Some((false, vec![(key.clone(), vec![])])),
            )
            .await;
            save(
                &store,
                "backfill/test/partial",
                empty,
                Some((true, vec![(key.clone(), vec![value(5, 6, 0.)])])),
            )
            .await;
            save(&store, "backfill/test/failure", empty, None).await;
        }
        let store = Store::open(&db).await.unwrap();
        let states = store.backfill_states().await.unwrap();
        let full = states["backfill/test/full"];
        let empty = states["backfill/test/empty"];
        let partial = states["backfill/test/partial"];
        let failure = states["backfill/test/failure"];
        assert_eq!(full.covered, Some((range.from, range.to)));
        assert!(!due(Some(full), Utc::now()));
        assert!(empty.succeeded.is_some() && empty.covered.is_none() && !empty.failed);
        assert!(partial.succeeded.is_some() && partial.failed && partial.covered.is_none());
        assert!(failure.succeeded.is_none() && failure.failed);
        assert!(!due(Some(partial), Utc::now()) && !due(Some(empty), Utc::now()));
        assert!(due(Some(partial), Utc::now() + Duration::days(8)));
        assert!(due(Some(empty), Utc::now() + Duration::days(31)));
        assert_eq!(
            store
                .read(Measure::Load, &key.area, range.from, at(7))
                .await
                .unwrap()[0]
                .values,
            vec![
                value(0, 2, 100.),
                value(2, 3, 0.),
                value(3, 4, 4.),
                value(5, 6, 0.)
            ]
        );
    }

    #[tokio::test]
    async fn rejected_overlapping_interval_does_not_claim_missing_coverage() {
        let store = Store::in_memory().await.unwrap();
        let range = Range {
            from: at(0),
            to: at(3),
        };
        let key = load();
        let job = "backfill/test/overlap";
        store
            .save(
                Answer::new("live", vec![(key.clone(), vec![value(1, 2, 100.)])]),
                Utc::now(),
            )
            .await;
        save(
            &store,
            job,
            range,
            Some((false, vec![(key.clone(), vec![value(0, 3, 200.)])])),
        )
        .await;
        let mark = store.backfill_states().await.unwrap()[job];
        assert!(mark.succeeded.is_some() && mark.failed && mark.covered.is_none());
        assert!(!due(Some(mark), Utc::now()));
        assert!(due(Some(mark), Utc::now() + Duration::days(8)));
        assert_eq!(
            store
                .read(Measure::Load, &key.area, range.from, range.to)
                .await
                .unwrap()[0]
                .values,
            vec![value(1, 2, 100.)]
        );
        save(
            &store,
            job,
            range,
            Some((
                false,
                vec![(
                    key.clone(),
                    vec![value(0, 1, 20.), value(1, 2, 300.), value(2, 3, 30.)],
                )],
            )),
        )
        .await;
        let mark = store.backfill_states().await.unwrap()[job];
        assert!(!mark.failed && mark.covered == Some((range.from, range.to)));
        assert_eq!(
            store
                .read(Measure::Load, &key.area, range.from, range.to)
                .await
                .unwrap()[0]
                .values,
            vec![value(0, 1, 20.), value(1, 2, 100.), value(2, 3, 30.)]
        );
    }

    #[tokio::test]
    async fn daily_plan_and_restart_keep_progress_past_newer_jobs() {
        let store = Store::in_memory().await.unwrap();
        let mut history = Backfill::new(
            Config {
                days: 400,
                flow_days: 30,
            },
            net::no_fetch(),
            store.clone(),
        );
        let make = |name: &str, end| {
            work(
                name,
                ReadAt::Grid {
                    index: 0,
                    direct: false,
                },
                Range {
                    from: at(end - 24),
                    to: at(end),
                },
            )
        };
        let old_jobs = || {
            vec![
                make("new", 0),
                make("old-a", -240),
                make("old-b", -264),
                make("old-c", -288),
            ]
        };
        history.replace_plan(old_jobs(), at(0).date_naive());
        // Small budget, two attempts, before midnight.
        history.cursor = 2;
        let last_attempted = history.jobs[1].job.clone();
        let newer = || {
            let mut v = (0..5)
                .map(|i| make(&format!("fresh-{i}"), 24))
                .collect::<Vec<_>>();
            v.extend(old_jobs());
            v
        };
        history.replace_plan(newer(), at(24).date_naive());
        assert_eq!(history.jobs[history.cursor].job, make("old-b", -264).job);
        // A restart is not allowed to start over with the five new jobs either.
        store.save_failure(&last_attempted, at(0)).await;
        let mut restarted = Backfill::new(
            Config {
                days: 400,
                flow_days: 30,
            },
            net::no_fetch(),
            store.clone(),
        );
        restarted.states = store.backfill_states().await.unwrap();
        restarted.replace_plan(newer(), at(24).date_naive());
        assert_eq!(
            restarted.jobs[restarted.cursor].job,
            make("old-b", -264).job
        );
    }

    #[tokio::test]
    async fn restart_after_midnight_seeks_past_disappeared_partial_block() {
        let store = Store::in_memory().await.unwrap();
        let config = Config {
            days: 400,
            flow_days: 30,
        };
        let make = |name: &str, from, to| {
            work(
                name,
                ReadAt::Grid {
                    index: 0,
                    direct: false,
                },
                Range {
                    from: at(from),
                    to: at(to),
                },
            )
        };
        let partial = make("weekly", -48, 0);
        // Only one attempt fit before a restart at midnight. The job no
        // longer exists because its incomplete delivery block grew.
        store.save_failure(&partial.job, at(0)).await;
        let mut history = Backfill::new(config, net::no_fetch(), store.clone());
        history.states = store.backfill_states().await.unwrap();
        let older = make("weekly", -216, -48);
        let mut jobs = vec![
            make("weekly", -48, 24),
            make("monthly", -144, 24),
            make("fresh", 0, 24),
            older,
        ];
        jobs.sort_by(order);
        assert!(jobs.iter().all(|job| job.job != partial.job));
        history.replace_plan(jobs, at(24).date_naive());
        assert_eq!(history.jobs[history.recent_cursor].range.to, at(-48));
        assert!(due(
            history
                .states
                .get(&history.jobs[history.recent_cursor].job)
                .copied(),
            at(24)
        ));
    }

    #[tokio::test]
    async fn british_fuelinst_history_keeps_late_publications_not_next_delivery_day() {
        let store = Store::in_memory().await.unwrap();
        let map = collector(store.clone(), Keys::default()).await;
        let (index, spec) = map
            .specs
            .iter()
            .enumerate()
            .find(|(_, s)| {
                s.provider == "elexon" && s.id.name == gb::FLOW && s.id.entity == "border:GB~NO-NO2"
            })
            .unwrap();
        let range = Range {
            from: at(-24),
            to: at(0),
        };
        let late = range.to - Duration::minutes(5);
        let fetch: Fetch = Arc::new(move |url| {
            let query: BTreeMap<_, _> = url.query_pairs().into_owned().collect();
            assert!(url.path().ends_with("FUELINST"));
            assert_eq!(
                query["publishDateTimeFrom"],
                super::super::net::iso(range.from)
            );
            assert_eq!(
                query["publishDateTimeTo"],
                super::super::net::iso(range.to + Duration::hours(1))
            );
            let body = serde_json::json!({"data":[
                {"publishTime":range.to + Duration::minutes(1), "startTime":late, "fuelType":"INTNSL", "generation":42},
                {"publishTime":range.to + Duration::minutes(6), "startTime":range.to, "fuelType":"INTNSL", "generation":99},
                {"publishTime":range.to + Duration::minutes(1), "startTime":late, "fuelType":"WIND", "generation":120}
            ]});
            Box::pin(async move { Some(serde_json::to_vec(&body).unwrap()) })
        });
        let owner = Power::new(fetch.clone(), net::no_post(), store.clone(), false);
        let mut history = Backfill::new(
            Config {
                days: 28,
                flow_days: 7,
            },
            fetch,
            store.clone(),
        );
        history.day = Some(Utc::now().date_naive());
        history.jobs = vec![work("test/british", ReadAt::BritishFlow { index }, range)];
        let deferred = AtomicBool::new(false);
        assert!(history.step(&map, &owner, &deferred).await.unwrap());
        let found = store
            .read(
                spec.measure,
                &spec.area,
                range.from,
                range.to + Duration::minutes(10),
            )
            .await
            .unwrap();
        assert_eq!(found[0].values, vec![Value::new(late, range.to, -42.)]);
        let origin = origins("GB")
            .iter()
            .find(|o| o.provider == "elexon" && o.kind == Kind::Generation)
            .unwrap();
        assert!(
            owner
                .historical_origin(
                    "GB",
                    "GB",
                    origin,
                    "backfill/test/gb-generation",
                    range,
                    &deferred
                )
                .await
                .unwrap()
        );
        let found = store
            .read(
                Measure::Generation,
                &origin.area("GB"),
                range.from,
                range.to + Duration::minutes(10),
            )
            .await
            .unwrap();
        assert_eq!(found[0].values, vec![Value::new(late, range.to, 120.)]);
        assert_eq!(
            fuelinst_publication_end(range.to, range.to + Duration::minutes(7)),
            range.to + Duration::minutes(7)
        );
    }

    #[tokio::test]
    async fn scheduler_reads_one_exact_range_and_resumes_without_second_request() {
        let store = Store::in_memory().await.unwrap();
        let map = collector(store.clone(), Keys::default()).await;
        let (index, spec) = map
            .specs
            .iter()
            .enumerate()
            .find(|(_, s)| s.group == Group::Price && s.provider == "entsoe" && s.id.entity == "FR")
            .unwrap();
        let range = Range {
            from: at(0),
            to: at(2),
        };
        let seen = Arc::new(AtomicUsize::new(0));
        let calls = seen.clone();
        let fetch: Fetch = Arc::new(move |url| {
            calls.fetch_add(1, Ordering::SeqCst);
            let query: BTreeMap<_, _> = url.query_pairs().into_owned().collect();
            assert_eq!(query["start"], super::super::net::iso(range.from));
            assert_eq!(query["end"], super::super::net::iso(range.to));
            assert_eq!(query["provider"], "entsoe");
            let body = serde_json::json!({"entity":"FR","name":PRICE,"provider":"entsoe","unit":"EUR/MWh","resolution":"PT1H","points":[
                {"valid_time":at(0),"value":0},{"valid_time":at(1),"value":23}
            ]});
            Box::pin(async move { Some(serde_json::to_vec(&body).unwrap()) })
        });
        let owner = Power::new(net::no_fetch(), net::no_post(), store.clone(), false);
        let job = || {
            work(
                "test/map",
                ReadAt::Grid {
                    index,
                    direct: false,
                },
                range,
            )
        };
        let configure = |store: Store| {
            Backfill::new(
                Config {
                    days: 28,
                    flow_days: 0,
                },
                fetch.clone(),
                store,
            )
        };
        let mut history = configure(store.clone());
        history.day = Some(Utc::now().date_naive());
        history.jobs = vec![job()];
        let defer = AtomicBool::new(false);
        assert!(history.step(&map, &owner, &defer).await.unwrap());
        assert_eq!(seen.load(Ordering::SeqCst), 1);
        assert!(!history.step(&map, &owner, &defer).await.unwrap());
        let mut restarted = configure(store.clone());
        restarted.states = store.backfill_states().await.unwrap();
        restarted.day = history.day;
        restarted.jobs = vec![job()];
        assert!(!restarted.step(&map, &owner, &defer).await.unwrap());
        assert_eq!(seen.load(Ordering::SeqCst), 1);
        let found = store
            .read(spec.measure, &spec.area, range.from, range.to)
            .await
            .unwrap();
        assert_eq!(found[0].values, vec![value(0, 1, 0.), value(1, 2, 23.)]);
        let mut offline = configure(store.only_read());
        assert!(!offline.step(&map, &owner, &defer).await.unwrap());
        assert_eq!(seen.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn duration_is_union_not_row_count() {
        let range = Range {
            from: at(0),
            to: at(4),
        };
        assert_eq!(
            seconds(&[value(0, 2, 0.), value(1, 2, 10.), value(3, 4, 8.)], range),
            3 * 3600
        );
        assert_eq!(
            seconds(&[value(-1, 1, 1.), value(1, 3, 1.), value(3, 5, 1.)], range),
            4 * 3600
        );
        assert_eq!(seconds(&[], range), 0);
    }
}
