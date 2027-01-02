//! What each type of production usually is at an hour of the day and a time of
//! the year, from nearby days and the same weeks of earlier years. Those are read from the Rebase
//! Grid API in the background once somebody asks about a zone, and kept.
use super::catalog::{grid_entity, zone_id};
use super::grid::{self, Pace};
use super::historical_usual::{self, RECENT_NORMAL_DAYS, SIDE_DAYS, YEARS};
use super::net::{Fetch, Local, allowed_in, midnight, uncached};
use super::origins::{GENERATION, entsoe_lacks};
use super::power::{generation_hours, listing};
use crate::error::{ApiError, Query};
use crate::rights::Credit;
use crate::rights::private_live::PRIVATE_LIVE_POWER_SCOPE;
use crate::store::{Answer, Area, Fetched, Key, Measure, Series, Store, Value};
use axum::{Router, extract::State, response::Response, routing::get};
use chrono::{DateTime, Duration, Months, NaiveDate, Timelike, Utc};
use chrono_tz::{Europe::Stockholm, Tz};
use futures_util::{StreamExt, stream};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{Arc, Mutex},
};

const SOURCE: &str = "rebase-entsoe";
/// Read beyond that, so that a zone is not read again every day.
const MARGIN_DAYS: i64 = 14;
/// The stored read covers the longest 60h production display (plus one
/// reference hour) without changing the existing provider fetch cadence.
const DISPLAY_PADDING_DAYS: i64 = 4;
const PRELIMINARY_DAYS: usize = 7;
const ESTABLISHED_DAYS: usize = 30;
/// Nine days in ten are between these shares of the days.
const LOW: f64 = 0.05;
const HIGH: f64 = 0.95;
/// How far back a type that has gone silent is looked for.
const RECENT_DAYS: i64 = 30;
/// A type that reports less of the time than this is not missed.
const STEADY: f64 = 0.75;
const RETRY: Duration = Duration::minutes(15);
const AT_ONCE: usize = 4;
/// When the page is to ask again: while earlier years are read, and after.
const READING_WAIT: Duration = Duration::seconds(5);
const WAIT: Duration = Duration::minutes(15);

/// Confidence in the normal range from the number of comparable complete
/// days. This describes the comparison, not the measurement's quality.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
#[cfg_attr(test, derive(utoipa::ToSchema))]
pub(super) enum NormalConfidence {
    /// 7–29 comparable days.
    Preliminary,
    /// 30 or more comparable days.
    Established,
}

/// Distribution of comparable hourly power (production or signed physical flow).
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[cfg_attr(test, derive(utoipa::ToSchema))]
#[cfg_attr(test, schema(as = UsualRange))]
pub(super) struct Usual {
    /// MW. One day in twenty was lower.
    pub(super) low: f64,
    /// MW. 25th percentile, the lower edge of the central half of comparable days.
    #[cfg_attr(test, schema(required = false))]
    pub(super) q25: f64,
    /// MW. The median: half of the days were lower.
    pub(super) normal: f64,
    /// MW. 75th percentile, the upper edge of the central half of comparable days.
    #[cfg_attr(test, schema(required = false))]
    pub(super) q75: f64,
    /// MW. One day in twenty was higher.
    pub(super) high: f64,
    /// Complete comparable days used. Older clients may ignore this metadata.
    #[cfg_attr(test, schema(required = false))]
    pub(super) days: usize,
    /// Preliminary (7–29 days) or established (30+), independent of source quality.
    #[cfg_attr(test, schema(required = false))]
    pub(super) confidence: NormalConfidence,
}
/// One strict complete native-hour mean, kept by UTC start so a displayed
/// hour uses its own exact local calendar, even across a midnight or DST.
#[derive(Clone, Copy)]
struct HourSample {
    start: DateTime<Utc>,
    mw: f64,
}
type Kinds = BTreeMap<String, Vec<HourSample>>;
type Range = (DateTime<Utc>, DateTime<Utc>);

fn local_date(at: DateTime<Utc>) -> NaiveDate {
    at.with_timezone(&Stockholm).date_naive()
}
/// The value that so large a share of the sorted ones is below.
pub(super) fn quantile(sorted: &[f64], share: f64) -> f64 {
    let place = share * (sorted.len() - 1) as f64;
    let (below, part) = (place.floor() as usize, place.fract());
    let above = (below + 1).min(sorted.len() - 1);
    sorted[below] + (sorted[above] - sorted[below]) * part
}

/// Shared quantiles of complete measured day-hours. Each day counts once;
/// do not imply a long statistical history from a week's worth of days.
pub(super) fn normal_range(mut days: Vec<f64>) -> Option<Usual> {
    days.retain(|v| v.is_finite());
    let count = days.len();
    if count < PRELIMINARY_DAYS {
        return None;
    }
    days.sort_by(f64::total_cmp);
    Some(Usual {
        low: quantile(&days, LOW),
        q25: quantile(&days, 0.25),
        normal: quantile(&days, 0.5),
        q75: quantile(&days, 0.75),
        high: quantile(&days, HIGH),
        days: count,
        confidence: if count >= ESTABLISHED_DAYS {
            NormalConfidence::Established
        } else {
            NormalConfidence::Preliminary
        },
    })
}

fn complete_mean(values: &[Value], start: DateTime<Utc>, cutoff: DateTime<Utc>) -> Option<f64> {
    let left = values
        .partition_point(|v| v.start < start)
        .saturating_sub(1);
    let right = values.partition_point(|v| v.start < start + Duration::hours(1));
    super::history::hourly(&values[left..right], start, cutoff)
        .filter(|m| !m.estimated && m.mw.is_finite())
        .map(|m| m.mw)
}

/// Compute strict measured means once for retained prior windows. A source
/// can change cadence, but no partial day-hour (or DST duplicate) counts.
fn prior_samples(tz: Tz, values: &[Value]) -> Vec<HourSample> {
    let starts: BTreeSet<_> = values
        .iter()
        .flat_map(|v| {
            let hour = |ts: DateTime<Utc>| {
                DateTime::from_timestamp(ts.timestamp().div_euclid(3600) * 3600, 0)
            };
            [hour(v.start), hour(v.end - Duration::seconds(1))]
                .into_iter()
                .flatten()
        })
        .collect();
    starts
        .into_iter()
        .filter_map(|start| {
            let local = start.with_timezone(&tz);
            if historical_usual::civil_hour(tz, local.date_naive(), local.hour()) != Some(start) {
                return None;
            }
            // These cached anniversary samples are years before the displayed
            // hour. A native interval (at most one hour long) may overlap
            // and finish after the comparison hour, just as in historical
            // replay; its end is still strictly before the displayed cutoff.
            complete_mean(values, start, start + Duration::hours(2))
                .map(|mw| HourSample { start, mw })
        })
        .collect()
}

fn comparison(
    prior: &[HourSample],
    recent: &[Value],
    calendar: &historical_usual::Calendar,
    cutoff: DateTime<Utc>,
) -> Option<Usual> {
    let days = calendar
        .windows
        .iter()
        .filter_map(|w| {
            if w.season + 1 == calendar.years.len() {
                complete_mean(recent, w.start, cutoff)
            } else {
                prior
                    .binary_search_by_key(&w.start, |s| s.start)
                    .ok()
                    .map(|idx| prior[idx].mw)
            }
        })
        .collect();
    normal_range(days)
}

/// When a type that reported steadily stopped, if it has no value since `shown`.
fn silent(values: &[Value], from: DateTime<Utc>, shown: DateTime<Utc>) -> Option<DateTime<Utc>> {
    let end = values.last()?.end;
    let covered: i64 = values.iter().map(|v| (v.end - v.start).num_seconds()).sum();
    let steady = covered as f64 >= (end - from).num_seconds() as f64 * STEADY;
    (end <= shown && steady && values.iter().any(|v| v.value != 0.0)).then_some(end)
}

/// Around the same date so many years earlier: the year, and the days to each side.
fn around(today: NaiveDate, years: u32, after: i64) -> Option<(NaiveDate, Range)> {
    let centre = today.checked_sub_months(Months::new(12 * years))?;
    let from = midnight(centre - Duration::days(SIDE_DAYS));
    let to = midnight(centre + Duration::days(after + 1));
    Some((centre, (from, to)))
}

/// One range of a zone that is read as a whole.
#[derive(Clone)]
struct Window {
    job: String,
    /// What is used of it today.
    needed: Range,
    /// What to read, which lasts for some days more.
    range: Range,
}

pub(super) struct Service {
    /// Not paced: each read here waits for a turn that nobody else wants.
    fetch: Fetch,
    pace: Arc<Pace>,
    store: Store,
    /// Zones that are being read.
    reading: Mutex<BTreeSet<String>>,
    /// Worked out per zone for a day, until more of it has been read.
    known: Mutex<BTreeMap<String, (NaiveDate, Arc<Kinds>)>>,
}

fn credit() -> Option<Credit> {
    allowed_in(PRIVATE_LIVE_POWER_SCOPE, SOURCE, "generation")
}

impl Service {
    pub(super) fn new(fetch: Fetch, pace: Arc<Pace>, store: Store) -> Self {
        Self {
            fetch,
            pace,
            store,
            reading: Mutex::default(),
            known: Mutex::default(),
        }
    }

    /// The ranges that are not in the database yet. One that could not be read
    /// is left alone for a while.
    async fn missing(&self, zone: &str, now: DateTime<Utc>) -> Result<Vec<Window>, sqlx::Error> {
        let today = local_date(now);
        let mut missing = Vec::new();
        let job = format!("usual/recent/{zone}");
        let read = self.store.fetched(&job).await?;
        let new_day = read.is_some_and(|r| !r.failed && local_date(r.attempted) != today);
        if new_day || Fetched::due(read, now, Duration::days(1), RETRY) {
            let from = midnight(today - Duration::days(RECENT_DAYS));
            missing.push(Window {
                job,
                // Not read twice in a day.
                needed: (from, midnight(today)),
                range: (from, now),
            });
        }
        for years in 1..=YEARS {
            let Some((centre, (from, to))) = around(today, years, SIDE_DAYS) else {
                continue;
            };
            let job = format!("usual/{}/{zone}", centre.format("%Y"));
            let read = self.store.fetched(&job).await?;
            let covered = read
                .and_then(|r| r.covered)
                .is_some_and(|(start, end)| start <= from && to <= end);
            let whole = covered && read.is_some_and(|r| !r.failed);
            if !whole && Fetched::due(read, now, RETRY, RETRY) {
                let wide = around(today, years, SIDE_DAYS + MARGIN_DAYS);
                let range = wide.map_or((from, to), |(_, range)| range);
                missing.push(Window {
                    job,
                    needed: (from, to),
                    range,
                });
            }
        }
        Ok(missing)
    }

    /// Reads one type and notes how it went, so that only what failed is read
    /// again.
    async fn one(&self, entity: &str, zone: &str, job: &str, kind: String, range: Range) -> bool {
        self.pace.spare(false).await;
        let wanted = grid::Wanted {
            entity,
            name: &format!("{GENERATION}{kind}"),
            provider: "entsoe",
            unit: "MW",
        };
        let values = grid::values(&self.fetch, wanted, range.0, range.1).await;
        let job = format!("{job}/{kind}");
        // Waiting for a turn takes a while.
        let now = Utc::now();
        let Some(values) = values else {
            self.store.save_failure(&job, now).await;
            return false;
        };
        let key = Key {
            measure: Measure::Generation,
            area: Area::Zone(zone.to_owned()),
            variant: kind,
            source: SOURCE,
            unit: "MW",
        };
        let answer = Answer {
            covers: Some(range),
            ..Answer::new(&job, vec![(key, values)])
        };
        self.store.save(answer, now).await;
        true
    }

    async fn read(&self, entity: &str, zone: &str, windows: Vec<Window>) {
        self.pace.spare(false).await;
        let names = listing(&self.fetch, entity).await;
        let kinds: Option<Vec<String>> = names.map(|names| {
            let own = names
                .iter()
                .filter(|(_, provider)| provider == "entsoe")
                .filter_map(|(name, _)| name.strip_prefix(GENERATION));
            own.map(str::to_owned).collect()
        });
        for Window { job, needed, range } in windows {
            let Some(kinds) = kinds.clone() else {
                self.store.save_failure(&job, Utc::now()).await;
                continue;
            };
            let (mut wanted, mut until) = (Vec::new(), range.1);
            for kind in kinds {
                match self.has(&job, &kind, needed).await {
                    // All of it lasts only as long as each type does.
                    Some(end) => until = until.min(end),
                    None => wanted.push(self.one(entity, zone, &job, kind, range)),
                }
            }
            let read: Vec<bool> = stream::iter(wanted).buffered(AT_ONCE).collect().await;
            let answer = Answer {
                partial: read.contains(&false),
                covers: Some((range.0, until)),
                ..Answer::new(&job, Vec::new())
            };
            self.store.save(answer, Utc::now()).await;
        }
    }

    /// How far an earlier try, in which other types failed, read this one, if
    /// that is enough.
    async fn has(&self, job: &str, kind: &str, (from, to): Range) -> Option<DateTime<Utc>> {
        let read = self.store.fetched(&format!("{job}/{kind}")).await;
        let covered = read.ok().flatten().filter(|r| !r.failed);
        let covered = covered.and_then(|r| r.covered);
        let (_, end) = covered.filter(|&(start, end)| start <= from && to <= end)?;
        Some(end)
    }

    async fn stored(&self, zone: &str, (from, to): Range) -> Result<Vec<Series>, sqlx::Error> {
        let area = Area::Zone(zone.to_owned());
        let mut found = self
            .store
            .read(Measure::Generation, &area, from, to)
            .await?;
        found.retain(|series| series.source == SOURCE && series.unit == "MW");
        Ok(found)
    }

    async fn kinds(
        &self,
        zone: &str,
        today: NaiveDate,
        reading: bool,
    ) -> Result<Arc<Kinds>, sqlx::Error> {
        let known = {
            let mut known = self.known.lock().expect("never held across a panic");
            // Each validated zone's derived normal is valid only for this
            // local day. Drop all older entries on the next derived read,
            // without revalidating a same-day hit in SQLite.
            known.retain(|_, (day, _)| *day == today);
            known.get(zone).cloned()
        };
        if let Some((_, kinds)) = known.filter(|(day, _)| *day == today) {
            return Ok(kinds);
        }
        let mut years: BTreeMap<String, Vec<HourSample>> = BTreeMap::new();
        if let Some(tz) = historical_usual::timezone(zone) {
            for (_, range) in (1..=YEARS).filter_map(|n| around(today, n, SIDE_DAYS)) {
                // Stored-only padding for hours earlier than today's local
                // date and for zones whose midnight differs from Stockholm.
                // Keep the existing provider windows/jobs/receipts unchanged.
                let range = (
                    range.0 - Duration::days(DISPLAY_PADDING_DAYS),
                    range.1 + Duration::days(DISPLAY_PADDING_DAYS),
                );
                for series in self.stored(zone, range).await? {
                    years
                        .entry(series.variant)
                        .or_default()
                        .extend(prior_samples(tz, &series.values));
                }
            }
        }
        for samples in years.values_mut() {
            samples.sort_by_key(|s| s.start);
            samples.dedup_by_key(|s| s.start);
        }
        let kinds = Arc::new(years);
        // While more is on its way it is worked out again each time.
        if !reading {
            let mut known = self.known.lock().expect("never held across a panic");
            known.insert(zone.to_owned(), (today, kinds.clone()));
        }
        Ok(kinds)
    }

    async fn answer(self: Arc<Self>, id: String, entity: String) -> Result<Body, sqlx::Error> {
        let zone = zone_id(&entity).unwrap_or(&entity).to_owned();
        let now = Utc::now();
        let mut body = Body {
            mode: "private-live-usual",
            next_change_ms: WAIT.num_milliseconds(),
            zone: id,
            reading: false,
            types: Vec::new(),
            source: None,
        };
        // The ENTSO-E baseline does not describe other sources' types.
        let Some(credit) =
            credit().filter(|_| !matches!(entity.as_str(), "GB" | "DK-DK1" | "DK-DK2" | "TR"))
        else {
            return Ok(body);
        };
        let missing = self.missing(&zone, now).await?;
        // Told as it was before looking, so that what arrives meanwhile is asked
        // for again.
        let (begin, reading) = {
            let mut reading = self.reading.lock().expect("never held across a panic");
            let begin = !missing.is_empty() && reading.insert(zone.clone());
            (begin, reading.contains(&zone))
        };
        if begin {
            // A task of its own, which the next questions do not wait for.
            let (service, zone) = (self.clone(), zone.clone());
            tokio::spawn(async move {
                // Also after a panic, or the zone would never be read again.
                let _done = Done(&service, &zone);
                service.read(&entity, &zone, missing).await;
            });
        }
        let tz = historical_usual::timezone(&zone).unwrap_or(Stockholm);
        let today = now.with_timezone(&tz).date_naive();
        let kinds = self.kinds(&zone, today, reading).await?;
        // Silence detection retains its existing last-month meaning.
        let from = midnight(local_date(now) - Duration::days(RECENT_DAYS));
        let comparison_from =
            midnight(today - Duration::days(RECENT_NORMAL_DAYS + DISPLAY_PADDING_DAYS));
        let length = generation_hours(&zone);
        let shown = now - Duration::hours(length);
        let mut silences: BTreeMap<String, DateTime<Utc>> = BTreeMap::new();
        let recent = self.stored(&zone, (comparison_from, now)).await?;
        for series in &recent {
            let first = series.values.partition_point(|v| v.start < from);
            let Some(end) = silent(&series.values[first..], from, shown) else {
                continue;
            };
            // Values that we have failed to read do not make the source silent.
            let job = format!("usual/recent/{zone}/{}", series.variant);
            let read = self.store.fetched(&job).await?.filter(|r| !r.failed);
            if read.and_then(|r| r.covered).is_some_and(|c| c.1 >= shown) {
                silences.insert(series.variant.clone(), end);
            }
        }
        let hour = DateTime::from_timestamp(now.timestamp().div_euclid(3600) * 3600, 0);
        let hours = hour.into_iter().flat_map(|hour| {
            // One ahead too, to tell what is usual late in the present hour.
            (-1..=length).rev().map(move |n| hour - Duration::hours(n))
        });
        let hours: Vec<_> = hours
            .filter_map(|start| {
                let cutoff = (start + Duration::hours(1)).min(now);
                historical_usual::calendar(tz, start + Duration::hours(1), cutoff)
                    .map(|calendar| (start, cutoff, calendar))
            })
            .collect();
        let names = kinds
            .keys()
            .chain(silences.keys())
            .chain(recent.iter().map(|s| &s.variant));
        // What is usual there is as low as the figures.
        let names: BTreeSet<&String> = names.filter(|k| !entsoe_lacks(&zone, k)).collect();
        body.types = names
            .into_iter()
            .map(|kind| Type {
                kind: kind.clone(),
                hours: {
                    let prior = kinds.get(kind).map_or(&[][..], Vec::as_slice);
                    let points = recent
                        .iter()
                        .find(|s| &s.variant == kind)
                        .map_or(&[][..], |s| s.values.as_slice());
                    hours
                        .iter()
                        .filter_map(|(start, cutoff, calendar)| {
                            comparison(prior, points, calendar, *cutoff).map(|usual| Hour {
                                start: *start,
                                usual,
                            })
                        })
                        .collect()
                },
                silent_since: silences.get(kind).copied(),
            })
            .filter(|t| !t.hours.is_empty() || t.silent_since.is_some())
            .collect();
        body.source = (!body.types.is_empty()).then_some(credit);
        if reading {
            body.reading = true;
            body.next_change_ms = READING_WAIT.num_milliseconds();
        }
        Ok(body)
    }
}

/// Ends the reading of a zone when dropped.
struct Done<'a>(&'a Service, &'a str);
impl Drop for Done<'_> {
    fn drop(&mut self) {
        if let Ok(mut known) = self.0.known.lock() {
            known.remove(self.1);
        }
        if let Ok(mut reading) = self.0.reading.lock() {
            reading.remove(self.1);
        }
    }
}

/// What is usual for one hour: average power in MW, from the same hour in the
/// preceding 45 local days and up to three prior annual windows. Nine
/// days in ten were between `low` and `high`.
#[derive(Serialize)]
#[cfg_attr(test, derive(utoipa::ToSchema))]
#[cfg_attr(test, schema(as = UsualHour))]
struct Hour {
    /// The beginning of the hour that it is about.
    start: DateTime<Utc>,
    #[serde(flatten)]
    usual: Usual,
}
/// What is usual for one type of production.
#[derive(Serialize)]
#[cfg_attr(test, derive(utoipa::ToSchema))]
#[cfg_attr(test, schema(as = UsualType))]
struct Type {
    /// Type of production, as in `/api/v1/live/production`.
    #[serde(rename = "type")]
    kind: String,
    /// Those that `/api/v1/live/production` can have values for. Empty if there
    /// is too little to tell what is usual.
    hours: Vec<Hour>,
    /// The end of the last value, for a type that the source has stopped
    /// reporting. Null when it still reports, or when that cannot be told.
    #[cfg_attr(test, schema(required = true))]
    silent_since: Option<DateTime<Utc>>,
}
/// What is usual for a zone's production.
#[derive(Serialize)]
#[cfg_attr(test, derive(utoipa::ToSchema))]
#[cfg_attr(test, schema(as = Usual))]
pub(super) struct Body {
    #[cfg_attr(test, schema(schema_with = super::api::private_live_usual))]
    mode: &'static str,
    /// When to ask again, in milliseconds from now.
    next_change_ms: i64,
    /// The zone as named in the request.
    zone: String,
    /// Earlier years are being read, so there may soon be more.
    reading: bool,
    /// Types with something to tell. Empty where nothing is known, and always
    /// in `GB`, `DK_1`, `DK2` and `TR`, whose types are divided in another way.
    types: Vec<Type>,
    /// Who is to be credited for the values. Null when `types` is empty.
    #[cfg_attr(test, schema(required = true))]
    source: Option<Credit>,
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(utoipa::IntoParams))]
#[cfg_attr(test, into_params(parameter_in = Query))]
struct Selection {
    /// Zone name as in `/api/v1/zones`.
    zone: String,
}

/// Get what production is usual
///
/// Per type and hour, for the same hours as `/api/v1/live/production` has, to
/// compare with. Earlier years are read in the background the first time, so
/// `reading` can be true and more come later.
#[cfg_attr(test, utoipa::path(
    get,
    path = "/api/v1/live/usual",
    operation_id = "getUsual",
    params(Selection),
    responses(
        (status = 200, description = "Successful response", body = Body, content_type = "application/json", headers(("Cache-Control" = String, description = "no-store"))),
        crate::error::responses::Denied,
        crate::error::responses::Invalid,
        crate::error::responses::UnknownZone,
        crate::error::responses::Database,
    )
))]
async fn respond(
    _: Local,
    State(service): State<Arc<Service>>,
    Query(selection): Query<Selection>,
) -> Result<Response, ApiError> {
    let id = selection.zone;
    let Some(entity) = grid_entity(&id) else {
        return Err(ApiError::ZONE);
    };
    Ok(uncached(service.answer(id, entity).await?))
}

pub(super) fn router(service: Service) -> Router {
    Router::new()
        .route("/api/v1/live/usual", get(respond))
        .with_state(Arc::new(service))
}

#[cfg(test)]
pub(super) fn openapi() -> utoipa::openapi::OpenApi {
    #[derive(utoipa::OpenApi)]
    #[openapi(paths(respond))]
    struct Api;
    <Api as utoipa::OpenApi>::openapi()
}

#[cfg(test)]
mod tests {
    use super::super::net::iso;
    use super::*;
    use serde_json::json;
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// The same value in every quarter of an hour that starts at `start`.
    fn quarters(start: DateTime<Utc>, value: f64) -> Vec<Value> {
        let step = Duration::minutes(15);
        (0..4)
            .map(|i| Value::new(start + step * i, start + step * (i + 1), value))
            .collect()
    }
    /// One hour a day at noon in Sweden, with values that count up from `first`.
    fn noons(year: i32, days: i64, first: f64) -> Vec<Value> {
        let start = midnight(NaiveDate::from_ymd_opt(year, 1, 1).unwrap()) + Duration::hours(12);
        (0..days)
            .flat_map(|d| quarters(start + Duration::days(d), first + d as f64))
            .collect()
    }

    #[test]
    fn thresholds_and_same_hour_recent_only_no_future_or_incomplete_days() {
        for days in [6, 7, 29, 30] {
            let start =
                midnight(NaiveDate::from_ymd_opt(2026, 1, 1).unwrap()) + Duration::hours(12);
            let target = start + Duration::days(35);
            let mut recent: Vec<_> = (1..=days)
                .flat_map(|d| quarters(target - Duration::days(d as i64), 0.))
                .collect();
            // The target, future days and incomplete, estimated or unverified
            // observations must never improve the confidence or quantiles.
            recent.extend(quarters(target, 9999.));
            recent.extend(quarters(target + Duration::days(1), 9999.));
            let bad = target - Duration::days(41);
            recent.push(Value::new(bad, bad + Duration::minutes(15), 9999.));
            let mut estimate = Value::new(
                bad - Duration::days(1),
                bad - Duration::days(1) + Duration::hours(1),
                9999.,
            );
            estimate.estimated = true;
            recent.push(estimate);
            let mut legacy = Value::new(
                bad - Duration::days(2),
                bad - Duration::days(2) + Duration::hours(1),
                9999.,
            );
            legacy.legacy_unverified = true;
            recent.push(legacy);
            recent.sort_by_key(|v| v.start);
            let calendar =
                historical_usual::calendar(Stockholm, target + Duration::hours(1), target).unwrap();
            let got = comparison(&[], &recent, &calendar, target);
            assert_eq!(got, normal_range(vec![0.; days]));
            if let Some(range) = got {
                assert_eq!(range.days, days);
                assert_eq!(
                    range.confidence,
                    if days < 30 {
                        NormalConfidence::Preliminary
                    } else {
                        NormalConfidence::Established
                    }
                );
            } else {
                assert_eq!(days, 6);
            }
        }
    }

    #[test]
    fn prior_samples_reject_partial_estimated_legacy_and_dst() {
        let start = midnight(NaiveDate::from_ymd_opt(2025, 1, 1).unwrap()) + Duration::hours(12);
        let mut points = quarters(start, 20.);
        let bad = start + Duration::days(1);
        points.push(Value::new(bad, bad + Duration::minutes(15), 9999.));
        let bad = bad + Duration::days(1);
        let mut v = Value::new(bad, bad + Duration::hours(1), 9999.);
        v.estimated = true;
        points.push(v);
        let bad = bad + Duration::days(1);
        let mut v = Value::new(bad, bad + Duration::hours(1), 9999.);
        v.legacy_unverified = true;
        points.push(v);
        // Both repeated autumn times for Stockholm local 02:00.
        let autumn: DateTime<Utc> = "2025-10-26T00:00:00Z".parse().unwrap();
        points.extend(quarters(autumn, 9999.));
        points.extend(quarters(autumn + Duration::hours(1), 9999.));
        points.sort_by_key(|v| v.start);
        let got = prior_samples(Stockholm, &points);
        assert_eq!(got.len(), 1);
        assert_eq!((got[0].start, got[0].mw), (start, 20.));
    }

    #[tokio::test]
    async fn old_derived_days_are_evicted_without_revalidating_a_current_hit() {
        let store = Store::in_memory().await.unwrap();
        let service = Service::new(
            super::super::net::no_fetch(),
            Arc::new(Pace::new(false)),
            store.clone(),
        );
        let today = local_date(Utc::now());
        let current: Arc<Kinds> = Arc::default();
        {
            let mut known = service.known.lock().unwrap();
            known.insert("FR".into(), (today, current.clone()));
            known.insert("BE".into(), (today - Duration::days(1), Arc::default()));
        }
        store.reader_pool().close().await;
        let result = service.kinds("FR", today, false).await.unwrap();
        assert!(Arc::ptr_eq(&current, &result));
        let known = service.known.lock().unwrap();
        assert_eq!(known.len(), 1);
        assert!(!known.contains_key("BE"));
    }

    #[test]
    fn quartiles_use_the_same_complete_sample_and_confidence_as_outer_percentiles() {
        assert!(normal_range(vec![1.; 6]).is_none());
        let r = normal_range(vec![60., 0., -20., 40., 20., -10., 10., f64::NAN]).unwrap();
        assert_eq!(r.days, 7);
        assert_eq!(r.confidence, NormalConfidence::Preliminary);
        assert!((r.low - -17.).abs() < 1e-8);
        assert_eq!((r.q25, r.normal, r.q75), (-5., 10., 30.));
        assert!((r.high - 54.).abs() < 1e-8);
        assert_eq!(normal_range(vec![0.; 30]).unwrap().q75, 0.);
        let r = normal_range((0..30).map(f64::from).collect()).unwrap();
        assert_eq!(r.confidence, NormalConfidence::Established);
        assert_eq!((r.q25, r.normal, r.q75), (7.25, 14.5, 21.75));
    }

    #[test]
    fn one_prior_season_is_enough_for_established_normal() {
        let target = midnight(NaiveDate::from_ymd_opt(2026, 1, 16).unwrap()) + Duration::hours(12);
        let prior = prior_samples(Stockholm, &noons(2025, 31, 0.));
        let cal =
            historical_usual::calendar(Stockholm, target + Duration::hours(1), target).unwrap();
        assert_eq!(
            comparison(&prior, &[], &cal, target),
            Some(Usual {
                low: 1.5,
                q25: 7.5,
                normal: 15.,
                q75: 22.5,
                high: 28.5,
                days: 31,
                confidence: NormalConfidence::Established
            })
        );
        let expected = Usual {
            low: 2.,
            q25: 10.,
            normal: 20.,
            q75: 30.,
            high: 38.,
            days: 41,
            confidence: NormalConfidence::Established,
        };
        assert_eq!(
            normal_range((0..41).map(f64::from).collect()),
            Some(expected)
        );
    }

    #[tokio::test]
    async fn live_answer_includes_recent_only_types_independent_of_fetch_receipts() {
        let store = Store::in_memory().await.unwrap();
        let now = Utc::now();
        let zone = "FR";
        let target = DateTime::from_timestamp(now.timestamp().div_euclid(3600) * 3600, 0).unwrap();
        let points: Vec<_> = (1..=8)
            .flat_map(|d| quarters(target - Duration::days(d), 42.))
            .collect();
        let key = Key {
            measure: Measure::Generation,
            area: Area::Zone(zone.into()),
            variant: "nuclear".into(),
            source: SOURCE,
            unit: "MW",
        };
        store
            .save(Answer::new("other-job", vec![(key, points)]), now)
            .await;
        // Pending/failed usual receipts cannot hide already stored production.
        let service = Arc::new(Service::new(
            super::super::net::no_fetch(),
            Arc::new(Pace::new(false)),
            store.clone(),
        ));
        let body = service
            .clone()
            .answer(zone.into(), grid_entity(zone).unwrap())
            .await
            .unwrap();
        let nuclear = body.types.iter().find(|t| t.kind == "nuclear").unwrap();
        let hour = nuclear.hours.iter().find(|h| h.start == target).unwrap();
        assert_eq!(
            (hour.usual.days, hour.usual.confidence, hour.usual.normal),
            (8, NormalConfidence::Preliminary, 42.)
        );
    }

    #[tokio::test]
    async fn anniversary_intervals_crossing_hour_match_historical_replay() {
        let store = Store::in_memory().await.unwrap();
        let now = Utc::now();
        let completed =
            DateTime::from_timestamp(now.timestamp().div_euclid(3600) * 3600, 0).unwrap();
        let zone = "FR";
        let tz = historical_usual::timezone(zone).unwrap();
        let (at, calendar) = (0..5)
            .find_map(|h| {
                let at = completed - Duration::hours(h);
                historical_usual::calendar(tz, at, at).map(|calendar| (at, calendar))
            })
            .unwrap();
        let target = at - Duration::hours(1);
        let kind = "hydro_water_reservoir";
        let key = Key {
            measure: Measure::Generation,
            area: Area::Zone(zone.into()),
            variant: kind.into(),
            source: SOURCE,
            unit: "MW",
        };
        let mut points = Vec::new();
        // Seven prior-year ordinary civil hours, each covered by three
        // contiguous 30-minute intervals starting at :45, :15 and :45.
        // Clipped duration weights are 15, 30 and 15 minutes.
        for w in calendar.windows.iter().filter(|w| w.season == 0).take(7) {
            for (offset, mw) in [(-15, -100.), (15, -50.), (45, -100.)] {
                let start = w.start + Duration::minutes(offset);
                points.push(Value::new(start, start + Duration::minutes(30), mw));
            }
        }
        // A selected-hour actual reading (not a comparable day); never
        // let its value leak into the normal distribution.
        points.extend(quarters(target, 9999.));
        store
            .save(Answer::new("other-job", vec![(key, points)]), now)
            .await;
        let service = Arc::new(Service::new(
            super::super::net::no_fetch(),
            Arc::new(Pace::new(false)),
            store.clone(),
        ));
        let live = service
            .answer(zone.into(), grid_entity(zone).unwrap())
            .await
            .unwrap();
        let normal = live.types.iter().find(|t| t.kind == kind).unwrap();
        let hour = normal.hours.iter().find(|h| h.start == target).unwrap();
        assert_eq!(hour.usual, normal_range(vec![-75.; 7]).unwrap());
        let reading = super::super::history::HistoryReading {
            kind: kind.into(),
            mw: Some(9999.),
            source: credit(),
            estimated: false,
            missing: Vec::new(),
        };
        let historical = historical_usual::baseline(&store, zone, at, &[reading])
            .await
            .unwrap();
        let historical = serde_json::to_value(historical).unwrap();
        assert_eq!(
            historical["types"][0]["range"],
            serde_json::to_value(hour.usual).unwrap()
        );
    }

    #[test]
    fn only_a_type_that_used_to_report_is_missed() {
        let from = DateTime::UNIX_EPOCH;
        let hours = |every: usize, count: i64, value: f64| -> Vec<Value> {
            let start = |h| from + Duration::hours(h);
            (0..count)
                .step_by(every)
                .map(|h| Value::new(start(h), start(h + 1), value))
                .collect()
        };
        let shown = from + Duration::hours(200);
        let ended = Some(from + Duration::hours(100));
        assert_eq!(silent(&hours(1, 100, 5.0), from, shown), ended);
        assert_eq!(silent(&hours(1, 201, 5.0), from, shown), None);
        assert_eq!(silent(&hours(3, 100, 5.0), from, shown), None);
        assert_eq!(silent(&hours(1, 100, 0.0), from, shown), None);
        assert_eq!(silent(&[], from, shown), None);
    }

    #[test]
    fn a_leap_day_has_a_date_in_other_years() {
        let day = NaiveDate::from_ymd_opt(2028, 2, 29).unwrap();
        let (centre, (from, to)) = around(day, 1, SIDE_DAYS).unwrap();
        assert_eq!(centre, NaiveDate::from_ymd_opt(2027, 2, 28).unwrap());
        assert_eq!((to - from).num_days(), 2 * SIDE_DAYS + 1);
    }

    /// Nuclear reports always, solar until five days ago. `broken` fails.
    fn fake(calls: Arc<AtomicUsize>, broken: Arc<Mutex<&'static str>>) -> Fetch {
        Arc::new(move |url: reqwest::Url| {
            calls.fetch_add(1, Ordering::SeqCst);
            let path: Vec<&str> = url.path().split('/').collect();
            let entity = path[4];
            let body = match path.get(6) {
                None => json!({"id": entity, "timeseries": [
                    {"name": format!("{GENERATION}nuclear"), "provider": "entsoe"},
                    {"name": format!("{GENERATION}solar"), "provider": "entsoe"},
                    {"name": "consumption.realised_load.total_load", "provider": "entsoe"},
                ]}),
                Some(name) => {
                    let asked = |key: &str| -> DateTime<Utc> {
                        let (_, value) = url.query_pairs().find(|(k, _)| k == key).unwrap();
                        value.parse().unwrap()
                    };
                    let until = match name.ends_with("solar") {
                        true => asked("end").min(Utc::now() - Duration::days(5)),
                        false => asked("end"),
                    };
                    let hours = (until - asked("start")).num_hours();
                    let point = |h| json!({"valid_time": iso(asked("start") + Duration::hours(h)), "value": 100.0});
                    json!({"entity": entity, "name": name, "provider": "entsoe", "unit": "MW",
                        "resolution": "PT1H", "points": (0..hours).map(point).collect::<Vec<_>>()})
                }
            };
            let broken = *broken.lock().unwrap();
            let down = !broken.is_empty() && url.path().contains(broken);
            Box::pin(async move { (!down).then(|| serde_json::to_vec(&body).unwrap()) })
        })
    }

    async fn settled(service: &Arc<Service>, id: &str) -> Body {
        let entity = grid_entity(id).unwrap();
        loop {
            let body = service.clone().answer(id.into(), entity.clone()).await;
            let body = body.unwrap();
            if !body.reading {
                return body;
            }
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
    }

    fn start(
        calls: &Arc<AtomicUsize>,
        broken: &Arc<Mutex<&'static str>>,
        store: &Store,
    ) -> Arc<Service> {
        let pace = Pace::of(std::time::Duration::ZERO, 1);
        let fetch = fake(calls.clone(), broken.clone());
        Arc::new(Service::new(fetch, Arc::new(pace), store.clone()))
    }

    #[tokio::test]
    async fn earlier_years_are_read_once_in_the_background_and_kept() {
        let store = Store::in_memory().await.unwrap();
        let (calls, broken) = (Arc::default(), Arc::default());
        let service = start(&calls, &broken, &store);
        let first = service.clone().answer("SE3".into(), "SE-SE3".into()).await;
        let first = first.unwrap();
        assert!(first.reading);
        let body = settled(&service, "SE3").await;
        let [nuclear, solar] = &body.types[..] else {
            panic!("two types")
        };
        assert_eq!(nuclear.hours.len(), 32);
        assert_eq!(nuclear.hours[0].usual.normal, 100.0);
        assert_eq!(nuclear.silent_since, None);
        let silent = Utc::now() - solar.silent_since.unwrap();
        assert_eq!((silent.num_days(), solar.hours.len()), (5, 32));
        assert!(body.source.is_some());
        // A list, then three years and the last month of each type.
        assert_eq!(calls.load(Ordering::SeqCst), 9);
        let again = start(&calls, &broken, &store);
        assert_eq!(settled(&again, "SE3").await.types.len(), 2);
        assert_eq!(calls.load(Ordering::SeqCst), 9);
    }

    #[tokio::test]
    async fn what_fails_is_read_again_later_and_the_rest_is_shown() {
        let store = Store::in_memory().await.unwrap();
        let calls = Arc::new(AtomicUsize::new(0));
        let broken = Arc::new(Mutex::new("nuclear"));
        let service = start(&calls, &broken, &store);
        let body = settled(&service, "SE3").await;
        assert_eq!(body.types.len(), 1);
        assert_eq!(calls.load(Ordering::SeqCst), 9);
        *broken.lock().unwrap() = "";
        assert_eq!(settled(&service, "SE3").await.types.len(), 1);
        assert_eq!(calls.load(Ordering::SeqCst), 9);
        store.age(RETRY).await;
        // Another list, and nuclear only.
        assert_eq!(settled(&service, "SE3").await.types.len(), 2);
        assert_eq!(calls.load(Ordering::SeqCst), 14);
    }

    #[tokio::test]
    async fn an_outage_of_our_own_does_not_make_the_source_silent() {
        let store = Store::in_memory().await.unwrap();
        let (calls, broken) = (Arc::default(), Arc::new(Mutex::new("")));
        let service = start(&calls, &broken, &store);
        let silent = |body: &Body| {
            body.types
                .iter()
                .filter(|t| t.silent_since.is_some())
                .count()
        };
        assert_eq!(silent(&settled(&service, "SE3").await), 1);
        // The last read is old, and then nothing answers.
        store.age(Duration::days(3)).await;
        *broken.lock().unwrap() = "entities";
        let body = settled(&service, "SE3").await;
        assert_eq!((body.types.len(), silent(&body)), (2, 0));
    }

    #[tokio::test]
    async fn nothing_is_asked_about_great_britain() {
        let store = Store::in_memory().await.unwrap();
        let calls = Arc::default();
        let service = start(&calls, &Arc::default(), &store);
        assert!(settled(&service, "GB").await.types.is_empty());
        assert_eq!(calls.load(Ordering::SeqCst), 0);
    }
}
