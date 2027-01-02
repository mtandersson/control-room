//! The map: day-ahead prices, physical flows and transfer capacity for all of
//! Europe, now or at an earlier time.
use super::catalog::{CatalogBorder, Kind};
use super::choice::{Capacity, Flow, Maximum, Point, Price, Used, credits};
use super::collect::{Cache, Collector, Progress, allowed, on_map, reviewed};
use super::frequency_history::{self, HistoricalFrequency};
use super::net::{Local, uncached};
use super::observed::{self, ObservedPeak};
use super::power::generation_hours;
use super::series::{Group, KEPT_DAYS, Spec};
use crate::error::{ApiError, Query};
use crate::places::ZONES as PLACES;
use crate::rights::Credit;
use crate::store::Value as Interval;
use crate::store::{Area, Status, Value};
use axum::{Router, extract::State, response::Response, routing::get};
use chrono::{DateTime, Duration, NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

async fn snapshot(
    collector: &Collector,
    zone: Option<&str>,
    at: Option<DateTime<Utc>>,
    stored_only: bool,
) -> Result<Snapshot, sqlx::Error> {
    let mut cache = collector.current().await;
    let now = Utc::now();
    let kept = now - Duration::days(KEPT_DAYS - 2);
    let mut frame = if let Some(at) = at.filter(|&at| at < kept && reviewed()) {
        drop(cache);
        let past = collector.past(at).await?;
        cache = collector.current().await;
        let mut frame = view(collector, &past, zone, now, Some(at));
        frame.progress = collector.progress(&cache);
        frame
    } else {
        view(collector, &cache, zone, now, at)
    };
    // Browsing already-stored chart observations must not change the
    // collector's network schedule. Normal map frames retain gap recovery.
    if !stored_only
        && reviewed()
        && at.is_none_or(|t| t >= now - Duration::days(KEPT_DAYS) - Duration::hours(1))
    {
        request_missing_flows(collector, &mut cache, &mut frame);
    }
    let empty = frame.borders.iter().all(|b| b.flow.is_none());
    frame.next_change_ms = next_change(collector, &cache, now, &frame.progress, empty);
    drop(cache);
    attach_peaks(collector, &mut frame, at.unwrap_or(now)).await;
    if let Some(at) = at {
        let (history, credits) = frequency_history::at(&collector.store, at).await;
        frame.historical_frequency = Some(history);
        for credit in credits {
            if !frame
                .sources
                .iter()
                .any(|c| c.attribution == credit.attribution)
            {
                frame.sources.push(credit);
            }
        }
    }
    Ok(frame)
}

async fn attach_peaks(collector: &Collector, frame: &mut Snapshot, cutoff: DateTime<Utc>) {
    // Share one read transaction across links regardless of zone selection.
    // These are indexed local reads, never provider calls, and do not hold the
    // collector's cache lock. Failure leaves the optional comparison absent.
    if let Ok(mut tx) = collector.store.reader_pool().begin().await {
        for border in &mut frame.borders {
            if let Ok((peak, credits)) = observed::of(&mut tx, border.a, border.b, cutoff).await {
                border.observed_peak = Some(peak);
                for credit in credits {
                    if !frame
                        .sources
                        .iter()
                        .any(|c| c.attribution == credit.attribution)
                    {
                        frame.sources.push(credit);
                    }
                }
            }
        }
        let _ = tx.commit().await;
    }
}

/// Reuse the collector's pacing and single in-flight read per series.
/// A frame with a gap in progress must not enter the slider's settled cache.
fn request_missing_flows(collector: &Collector, cache: &mut Cache, view: &mut Snapshot) {
    if collector.store.is_read_only() {
        return;
    }
    let now = view.generated_at;
    let at = view.at.unwrap_or(now);
    for (border, shown) in collector.catalog.borders.iter().zip(&mut view.borders) {
        if shown.flow.is_some() {
            continue;
        }
        let id = super::series::SeriesId {
            entity: border.entity.clone(),
            name: super::series::FLOW.into(),
        };
        let entry = cache.entries.entry(id).or_default();
        // New series already have a full initial collection scheduled.
        if entry.due.is_none() && !entry.reading {
            continue;
        }
        if !entry.reading
            && entry
                .retry_gap
                .is_none_or(|(from, until)| at < from || now >= until)
        {
            // Keep the normal oldest-due ordering so gaps cannot starve
            // initial reads or overdue prices and capacities.
            entry.due = entry.due.map(|due| due.min(now));
            entry.requested = Some(entry.requested.map_or(at, |old| old.min(at)));
        }
        if entry.reading || entry.requested.is_some() {
            shown.flow_status = Status::Pending;
            entry.awaited = true;
            if entry.values.is_some() || entry.failed {
                view.progress.read = view.progress.read.saturating_sub(1);
            }
        }
    }
}

/// When the map is worth asking for again.
fn next_change(
    collector: &Collector,
    cache: &Cache,
    now: DateTime<Utc>,
    progress: &Progress,
    empty: bool,
) -> i64 {
    let filling = progress.read < progress.total;
    let next = collector.next_change(cache, now, on_map, filling, empty);
    next.num_milliseconds()
}

/// The credits for what is shown, each once.
pub(super) fn credited(mut used: Vec<Used>) -> Vec<Credit> {
    used.sort_unstable();
    used.dedup();
    let used = used.into_iter();
    let mut credits: Vec<Credit> = used
        .filter_map(|(provider, series)| allowed(provider, series))
        .collect();
    credits.dedup_by_key(|c| c.attribution);
    credits
}

/// The values now, or those that applied `at` an earlier time. An earlier time
/// shows only what covers it: a gap stays a gap.
fn view(
    collector: &Collector,
    cache: &Cache,
    selected: Option<&str>,
    generated_at: DateTime<Utc>,
    at: Option<DateTime<Utc>>,
) -> Snapshot {
    scoped_view(collector, cache, selected, generated_at, at, None)
}

fn scoped_view(
    collector: &Collector,
    cache: &Cache,
    selected: Option<&str>,
    generated_at: DateTime<Utc>,
    at: Option<DateTime<Utc>>,
    only: Option<&'static CatalogBorder>,
) -> Snapshot {
    let (now, past) = (at.unwrap_or(generated_at), at.is_some());
    let (catalog, keys) = (collector.catalog, collector.keys);
    let mut used: Vec<Used> = Vec::new();
    let mut series = Vec::new();
    let mut series_source = None;
    let mut zones = Vec::new();
    let mut prices = std::collections::HashMap::new();
    for zone in &catalog.zones {
        if only.is_some_and(|link| link.a != zone.id && link.b != zone.id) {
            continue;
        }
        let Some(place) = PLACES.iter().find(|p| p.id == zone.id) else {
            continue;
        };
        let price = Price::of(zone, cache, keys, now).unwrap_or_else(|| Price::new(Status::None));
        used.extend(price.used);
        if selected == Some(zone.id.as_str()) {
            // The part of it around the shown time.
            let near = Duration::hours(48);
            let around = |p: &Point| now - near < p.value.start && p.value.start < now + near;
            series = price.series.iter().copied().filter(around).collect();
            series_source = price.series_source;
        }
        prices.insert(zone.id.as_str(), price.series);
        zones.push(ZoneView {
            id: &zone.id,
            label: place.label,
            longitude: place.longitude,
            latitude: place.latitude,
            status: price.status,
            price: price.current,
            source: price.source,
            note: price.note,
        });
    }
    let mut borders = Vec::new();
    let mut flow_series = Vec::new();
    for border in only.map_or(catalog.borders.as_slice(), std::slice::from_ref) {
        let chosen = Flow::of(border, cache, now, past);
        let flow = chosen.reading.map(|v| Reading {
            at: v.start,
            mw: v.value,
            source: chosen.operator,
        });
        let mut served = flow.is_some();
        if selected.is_some_and(|zone| zone == border.a || zone == border.b) {
            // As far back as production, or the balance has no hour in common.
            let from = now - Duration::hours(generation_hours(selected.unwrap_or_default()));
            let points = chosen.entry.into_iter().flat_map(|e| e.values());
            let points = points.filter(|v| from <= v.start && v.end <= now);
            let points: Vec<Value> = points.copied().collect();
            served |= !points.is_empty();
            flow_series.push(FlowSeries {
                a: &border.a,
                b: &border.b,
                source: chosen.entry.and_then(|e| match e.sources.as_slice() {
                    [source] => Some(*source),
                    _ => None,
                }),
                points,
            });
        }
        if served {
            used.extend(credits(chosen.entry, Group::Flow));
        }
        let capacity = Capacity::of(border, cache, keys);
        let price_spread = flow.filter(|f| f.mw != 0.0).and_then(|f| {
            let at_flow = |id: &str| {
                prices
                    .get(id)?
                    .iter()
                    .map(|p| p.value)
                    .find(|v| v.start <= f.at && f.at < v.end)
                    .map(|v| v.value)
            };
            Some((at_flow(&border.b)? - at_flow(&border.a)?) * f.mw.signum())
        });
        borders.push(BorderView {
            id: link_id(border),
            price_spread,
            a: &border.a,
            b: &border.b,
            flow,
            flow_status: chosen.entry.map_or(Status::Pending, |e| e.status()),
            capacity_kind: capacity.as_ref().map(|c| c.kind),
            capacity_now: capacity.as_ref().and_then(|c| c.latest(now, past)),
            capacity_at_flow: capacity.as_ref().zip(flow).map(|(c, f)| c.at(f.at)),
            observed_peak: None,
        });
        used.extend(capacity.into_iter().flat_map(|c| c.used));
    }
    let progress = collector.progress(cache);
    let empty = borders.iter().all(|b| b.flow.is_none());
    Snapshot {
        next_change_ms: next_change(collector, cache, generated_at, &progress, empty),
        mode: "private-live-europe",
        generated_at,
        at,
        progress,
        zones,
        borders,
        series_zone: selected.map(str::to_owned),
        series_source,
        series,
        flow_series,
        sources: credited(used),
        rates: rates(collector, cache, now, past),
        historical_frequency: None,
    }
}

/// The exchange rates in use, whether or not a price needs one right now.
fn rates(collector: &Collector, cache: &Cache, now: DateTime<Utc>, past: bool) -> Vec<RateView> {
    let specs = collector.specs.iter().filter(|s| s.group == Group::Rate);
    let view = |spec: &Spec| {
        let Area::Currency(currency) = &spec.area else {
            return None;
        };
        let entry = cache.entries.get(&spec.id)?;
        let sek = spec.id.name == super::rates::SEK.series;
        let rate = if sek {
            super::rates::sek_rate_at(entry.values(), now, past)?
        } else {
            *entry.values().iter().rfind(|v| v.start <= now)?
        };
        // The day's name where the bank is, as its midnight may be the evening
        // before in UTC.
        let date = (rate.start + (rate.end - rate.start) / 2).date_naive();
        Some(RateView {
            currency: currency.clone(),
            per_euro: if sek { rate.value } else { 1.0 / rate.value },
            date,
            status: entry.status(),
            source: allowed(spec.provider, Group::Rate.rights())?,
        })
    };
    specs.filter_map(view).collect()
}

/// A zone on the map and its price.
#[derive(Serialize)]
#[cfg_attr(test, derive(utoipa::ToSchema))]
#[cfg_attr(test, schema(as = EuropeZone))]
struct ZoneView {
    /// Zone name as in `/api/v1/zones`.
    id: &'static str,
    /// The zone's name for people, in English.
    label: &'static str,
    /// Degrees east, WGS 84, for the label on the map.
    longitude: f64,
    /// Degrees north, WGS 84, for the label on the map.
    latitude: f64,
    /// What there is to show of the price. It can be `ok` while `price` is
    /// null. `none` when no source that is read has one for the zone; some take
    /// a key. For a time more than five days back it tells whether there are
    /// stored prices around it.
    status: Status,
    /// Price in EUR/MWh in the delivery interval that applies at the shown
    /// time. Null when not known; a negative price and zero are real.
    #[cfg_attr(test, schema(required = true))]
    price: Option<Interval>,
    /// Provider of `price`. Omitted when it is the day-ahead price from
    /// ENTSO-E.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, schema(value_type = String))]
    source: Option<&'static str>,
    /// Which measure the price is and how it was converted to EUR. Omitted for
    /// an ordinary price that was set in EUR.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, schema(value_type = String))]
    note: Option<String>,
}
/// A measured physical flow over a border.
#[derive(Clone, Copy, Serialize)]
#[cfg_attr(test, derive(utoipa::ToSchema))]
#[cfg_attr(test, schema(as = FlowReading))]
struct Reading {
    /// The beginning of the interval that was measured.
    at: DateTime<Utc>,
    /// Average power in MW. Positive goes from `a` to `b`, negative from `b` to
    /// `a`, and zero is no flow.
    mw: f64,
    /// Provider, set for a grid operator's own reading. Omitted when it is from
    /// ENTSO-E.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, schema(value_type = String))]
    source: Option<&'static str>,
}
/// Flow and transfer capacity between two zones. `a` and `b` give the direction
/// and nothing else.
#[derive(Serialize)]
#[cfg_attr(test, derive(utoipa::ToSchema))]
#[cfg_attr(test, schema(as = EuropeBorder))]
struct BorderView {
    /// Canonical link identifier for GET /api/v1/live/links/{id}.
    id: String,
    /// Price where the power goes minus price where it comes from, in EUR/MWh,
    /// at the time of the flow. Negative when it goes towards the lower price.
    /// Null when a price is not known or nothing flows.
    #[cfg_attr(test, schema(required = true))]
    price_spread: Option<f64>,
    /// The zone that positive flow leaves.
    a: &'static str,
    /// The zone that positive flow enters.
    b: &'static str,
    /// The latest physical flow, or the one at the asked time. Null when there
    /// is none that is recent enough.
    #[cfg_attr(test, schema(required = true))]
    flow: Option<Reading>,
    /// How the reads of the flow are doing. It can be `ok` while `flow` is
    /// null. For a time more than five days back it tells whether there are
    /// stored values around it.
    flow_status: Status,
    /// Which measure the capacities are. Null when there is none that can be
    /// read; some take an ENTSO-E key.
    #[cfg_attr(test, schema(required = true))]
    capacity_kind: Option<Kind>,
    /// What applies now or, as some sources are late, did at most 12 hours ago;
    /// see its `at`. For an earlier time only what applied then. Null when not
    /// known.
    #[cfg_attr(test, schema(required = true))]
    capacity_now: Option<Maximum>,
    /// What applied at the time of `flow`, to compare the two. Null without a
    /// flow or a measure of capacity.
    #[cfg_attr(test, schema(required = true))]
    capacity_at_flow: Option<Maximum>,
    /// Optional historic measured reference for each border, from
    /// reported completed intervals at or before the snapshot (all retained
    /// history). A peak is supported by a separate interval from the same
    /// publisher within 20% of its magnitude among the top three; not a rating.
    #[serde(skip_serializing_if = "Option::is_none")]
    observed_peak: Option<ObservedPeak>,
}
/// Everything on the map at one time, and more about one zone if asked for.
#[derive(Serialize)]
#[cfg_attr(test, derive(utoipa::ToSchema))]
#[cfg_attr(test, schema(as = EuropeSnapshot))]
pub(super) struct Snapshot {
    #[cfg_attr(test, schema(schema_with = super::api::private_live_europe))]
    mode: &'static str,
    /// When the answer was put together.
    generated_at: DateTime<Utc>,
    /// When to ask again, in milliseconds from now. A change can come sooner;
    /// `/api/v1/live/changes` tells of it.
    next_change_ms: i64,
    /// The time that was asked for, or now if that was still to come. Null when
    /// none was asked for.
    #[cfg_attr(test, schema(required = true))]
    at: Option<DateTime<Utc>>,
    /// How far the collection behind the map has come.
    progress: Progress,
    /// Every zone on the map, also those without a price.
    zones: Vec<ZoneView>,
    /// Every border on the map, also those without a flow.
    borders: Vec<BorderView>,
    /// The zone named in the request, which `series`, `series_source` and
    /// `flow_series` are for. Null when none was named.
    #[cfg_attr(test, schema(required = true))]
    series_zone: Option<String>,
    /// Provider of `series`. Omitted when it is the day-ahead price from
    /// ENTSO-E. It can differ from the zone's `source`, which is that of the
    /// shown price. Values that only fill in name their own source.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, schema(value_type = String))]
    series_source: Option<&'static str>,
    /// Prices in EUR/MWh of `series_zone` within 48 hours of the shown time,
    /// oldest first. Empty when none are known or no zone was named.
    series: Vec<Point>,
    /// Flows on every border of `series_zone`, also those without values. Empty
    /// when no zone was named.
    flow_series: Vec<FlowSeries>,
    /// Who is to be credited for the values in the answer, each once. Those of
    /// the exchange rates are in `rates`.
    sources: Vec<Credit>,
    /// Exchange rates in use, whether or not a shown price needs them.
    rates: Vec<RateView>,
    /// Actual stored synchronous-area frequency samples at the selected
    /// historical instant, omitted for a live snapshot.
    #[serde(skip_serializing_if = "Option::is_none")]
    historical_frequency: Option<HistoricalFrequency>,
}
/// A currency's euro reference rate, including currencies used for future display conversions.
#[derive(Serialize)]
#[cfg_attr(test, derive(utoipa::ToSchema))]
#[cfg_attr(test, schema(as = ExchangeRate))]
struct RateView {
    /// ISO 4217 code of the currency.
    currency: String,
    /// Units of the currency for one euro.
    per_euro: f64,
    /// The day the rate was set for, where the bank is.
    date: NaiveDate,
    /// How the reads of the rate are doing.
    status: Status,
    /// Who is to be credited for the rate.
    source: Credit,
}
/// Physical flow over one border in time. Positive is `a` → `b`.
#[derive(Serialize)]
#[cfg_attr(test, derive(utoipa::ToSchema))]
struct FlowSeries {
    /// The zone that positive flow leaves.
    a: &'static str,
    /// The zone that positive flow enters.
    b: &'static str,
    /// Exact registry source if the stored series has a single publisher/route.
    /// Omitted for mixed or unknown origins.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, schema(value_type = String))]
    source: Option<&'static str>,
    /// Average power in MW, oldest first, for the 30 hours up to the shown
    /// time, or 60 in zones that report late. Empty when there are none.
    points: Vec<Interval>,
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(utoipa::IntoParams))]
#[cfg_attr(test, into_params(parameter_in = Query))]
struct Selection {
    /// Adds the series of this zone, named as in `/api/v1/zones`. Without it,
    /// or with a name that is not on the map, they are empty.
    zone: Option<String>,
    /// Shows an earlier time instead of the present, in RFC 3339. A time to
    /// come counts as now.
    at: Option<DateTime<Utc>>,
    /// When true, use only cached and stored data and do not schedule missing
    /// flow reads. The default retains the map's usual gap recovery.
    stored_only: Option<bool>,
}

/// Get the map of Europe
///
/// Price of every zone, and flow and transfer capacity of every border, now or
/// at an earlier time. An earlier time shows only values that cover it: a gap
/// stays a gap. The answer is what has already been collected, so it is quick
/// and an empty part has a status that says why.
#[cfg_attr(test, utoipa::path(
    get,
    path = "/api/v1/live/europe",
    operation_id = "getEurope",
    params(Selection),
    responses(
        (status = 200, description = "Successful response", body = Snapshot, content_type = "application/json", headers(("Cache-Control" = String, description = "no-store"))),
        crate::error::responses::Denied,
        crate::error::responses::Invalid,
        crate::error::responses::Database,
    )
))]
async fn europe(
    _: Local,
    State(collector): State<Arc<Collector>>,
    Query(selection): Query<Selection>,
) -> Result<Response, ApiError> {
    let zone = selection.zone.as_deref();
    // Nothing has happened after now.
    let at = selection
        .at
        .map(|at| at.clamp(DateTime::UNIX_EPOCH, Utc::now()));
    Ok(uncached(
        snapshot(&collector, zone, at, selection.stored_only.unwrap_or(false)).await?,
    ))
}

fn link_id(border: &CatalogBorder) -> String {
    format!("{}-{}", border.a, border.b)
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(utoipa::IntoParams))]
#[cfg_attr(test, into_params(parameter_in = Query))]
struct LinkQuery {
    /// RFC 3339 instant. Defaults to now and clamps future times to now.
    at: Option<DateTime<Utc>>,
}

/// A single interconnector and the publishers behind its measurements.
#[derive(Serialize)]
#[cfg_attr(test, derive(utoipa::ToSchema))]
struct LinkSnapshot {
    /// Effective instant for the lookup and historical peak cutoff.
    at: DateTime<Utc>,
    /// Flow, capacity and observed peaks in canonical direction order.
    link: BorderView,
    /// Attribution for the values returned.
    sources: Vec<Credit>,
}

/// Get a link by ID
///
/// Use the canonical ID from the Europe map, for example SE3-SE4.
/// Reads cached and stored data without scheduling provider requests.
#[cfg_attr(test, utoipa::path(
    get, path = "/api/v1/live/links/{id}", operation_id = "getLink",
    params(("id" = String, Path, description = "Canonical link ID from the Europe map."), LinkQuery),
    responses(
        (status = 200, description = "One link", body = LinkSnapshot, headers(("Cache-Control" = String, description = "no-store"))),
        (status = 404, description = "Unknown link ID", body = ApiError),
        crate::error::responses::Denied,
        crate::error::responses::Invalid,
        crate::error::responses::Database,
    )
))]
async fn link(
    _: Local,
    State(collector): State<Arc<Collector>>,
    axum::extract::Path(id): axum::extract::Path<String>,
    Query(query): Query<LinkQuery>,
) -> Result<Response, ApiError> {
    let border = collector
        .catalog
        .borders
        .iter()
        .find(|b| link_id(b) == id)
        .ok_or(ApiError::NOT_FOUND)?;
    let now = Utc::now();
    let at = query.at.map(|t| t.clamp(DateTime::UNIX_EPOCH, now));
    let read = |cache: &Cache| scoped_view(&collector, cache, None, now, at, Some(border));
    let mut frame =
        if let Some(t) = at.filter(|&t| t < now - Duration::days(KEPT_DAYS - 2) && reviewed()) {
            read(&collector.past(t).await?)
        } else {
            read(&*collector.current().await)
        };
    let cutoff = at.unwrap_or(now);
    attach_peaks(&collector, &mut frame, cutoff).await;
    Ok(uncached(LinkSnapshot {
        at: cutoff,
        link: frame.borders.pop().ok_or(ApiError::NOT_FOUND)?,
        sources: frame.sources,
    }))
}

pub(super) fn router(collector: Arc<Collector>) -> Router {
    Router::new()
        .route("/api/v1/live/europe", get(europe))
        .route("/api/v1/live/links/{id}", get(link))
        .with_state(collector)
}

#[cfg(test)]
pub(super) fn openapi() -> utoipa::openapi::OpenApi {
    #[derive(utoipa::OpenApi)]
    #[openapi(paths(europe, link))]
    struct Api;
    <Api as utoipa::OpenApi>::openapi()
}

#[cfg(test)]
mod tests {
    use super::super::collect::Entry;
    use super::super::collect::tests::{
        ENTSOE, collector_of, fake, read_all, service, with_keys, with_platform,
    };
    use super::super::net::Fetch;
    use super::super::series::{FLOW, Keys, SeriesId, Spec};
    use super::super::sources::{self, Source};
    use super::*;
    use crate::store::{Answer, Store};
    use axum::http::{StatusCode, header};
    use axum::{body::Body, http::Request};
    use serde_json::Value as Json_;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use tower::ServiceExt;

    /// The routes once everything has been read.
    async fn router(collector: Collector) -> Router {
        read_all(&collector).await;
        super::router(Arc::new(collector))
    }

    async fn request(app: &Router, host: &str) -> (StatusCode, Json_) {
        request_path(app, host, "/api/v1/live/europe?zone=FR").await
    }

    async fn request_path(app: &Router, host: &str, path: &str) -> (StatusCode, Json_) {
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

    #[tokio::test]
    async fn link_by_id_matches_map_and_checks_access() {
        let app = router(service(fake(Arc::default())).await).await;
        let earlier =
            (Utc::now() - Duration::hours(1)).to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
        let (_, map) = request_path(
            &app,
            "localhost",
            &format!("/api/v1/live/europe?at={earlier}"),
        )
        .await;
        let expected = map["borders"]
            .as_array()
            .unwrap()
            .iter()
            .find(|b| b["id"] == "SE3-SE4")
            .unwrap();
        let path = "/api/v1/live/links/SE3-SE4";
        let (status, body) = request_path(&app, "localhost", path).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["link"]["id"], "SE3-SE4");
        assert!(body.get("borders").is_none());
        assert_eq!(
            request_path(&app, "example.org", path).await.0,
            StatusCode::FORBIDDEN
        );
        assert_eq!(
            request_path(&app, "localhost", "/api/v1/live/links/unknown")
                .await
                .0,
            StatusCode::NOT_FOUND
        );
        assert_eq!(
            request_path(&app, "localhost", &format!("{path}?at=bad"))
                .await
                .0,
            StatusCode::BAD_REQUEST
        );
        let (_, past) = request_path(&app, "localhost", &format!("{path}?at={earlier}")).await;
        assert_eq!(past["at"], earlier);
        assert_eq!(&past["link"], expected);
    }

    #[tokio::test]
    async fn earlier_map_frame_reads_frequency_only_at_requested_instant() {
        let collector = service(fake(Arc::default())).await;
        let at = Utc::now() - Duration::hours(2);
        let measured = at - Duration::seconds(5);
        frequency_history::save(
            &collector.store,
            "NSA",
            "rebase-svk",
            &[Value::new(measured, measured + Duration::seconds(1), 50.03)],
            at,
        )
        .await;
        let live = serde_json::to_value(
            snapshot(&collector, Some("SE3"), None, false)
                .await
                .unwrap(),
        )
        .unwrap();
        assert!(live.get("historical_frequency").is_none());
        let frame = serde_json::to_value(
            snapshot(&collector, Some("SE3"), Some(at), false)
                .await
                .unwrap(),
        )
        .unwrap();
        let sample = &frame["historical_frequency"]["areas"][0]["sample"];
        assert_eq!(sample["hz"], 50.03);
        assert_eq!(
            serde_json::from_value::<DateTime<Utc>>(sample["at"].clone()).unwrap(),
            measured
        );
        let missing = serde_json::to_value(
            snapshot(
                &collector,
                Some("SE3"),
                Some(at - Duration::hours(1)),
                false,
            )
            .await
            .unwrap(),
        )
        .unwrap();
        assert!(missing["historical_frequency"]["areas"][0]["sample"].is_null());
    }

    #[tokio::test]
    async fn values_keep_their_direction_and_measure() {
        let app = router(service(fake(Arc::default())).await).await;
        let (_, body) = request(&app, "localhost").await;
        assert_eq!(body["progress"]["read"], body["progress"]["total"]);
        assert_eq!(body["progress"]["failed"], 0);
        // Nothing is on its way, so the page can wait.
        let wait = body["next_change_ms"].as_i64().unwrap();
        assert!((1..=15 * 60 * 1000).contains(&wait));
        let border = body["borders"]
            .as_array()
            .unwrap()
            .iter()
            .find(|b| b["a"] == "DE_LU" && b["b"] == "FR")
            .unwrap()
            .clone();
        assert_eq!(border["capacity_kind"], "core");
        assert_eq!(border["capacity_at_flow"]["a_to_b"], 10.0);
        assert_eq!(border["capacity_now"]["b_to_a"], 20.0);
        assert!(border["capacity_now"]["at"].is_string());
        assert_eq!(border["flow"]["mw"], 30.0);
        assert!(border["observed_peak"].is_object());
        assert!(
            body["borders"]
                .as_array()
                .unwrap()
                .iter()
                .all(|b| b["observed_peak"].is_object())
        );
        assert!(!body["series"].as_array().unwrap().is_empty());
    }

    #[tokio::test]
    async fn britain_comes_from_its_own_sources_in_euro() {
        // Anchor both synthetic flow publishers to one hour. The normal Grid
        // fixture rounds down to the current hour, whereas Elexon is normally
        // now minus 30 seconds; during the first 30 seconds of an hour the
        // Grid fixture would actually be newer, and correctly win instead.
        // This scenario specifically tests a newer Elexon measurement.
        let anchor =
            DateTime::<Utc>::from_timestamp(Utc::now().timestamp().div_euclid(3600) * 3600, 0)
                .unwrap();
        let other = fake(Arc::default());
        let fetch: Fetch = Arc::new(move |url| {
            let fuel = url.path().ends_with("FUELINST");
            let grid_flow =
                url.host_str() == Some("grid.rebase.energy") && url.path().contains(FLOW);
            let result = other(url);
            Box::pin(async move {
                let body = result.await?;
                if !fuel && !grid_flow {
                    return Some(body);
                }
                let mut data: Json_ = serde_json::from_slice(&body).ok()?;
                if fuel {
                    for row in data["data"].as_array_mut()? {
                        row["startTime"] = serde_json::json!(anchor);
                    }
                }
                if grid_flow {
                    let points = data["points"].as_array_mut()?;
                    let count = points.len();
                    for (i, point) in points.iter_mut().enumerate() {
                        point["valid_time"] =
                            serde_json::json!(anchor - Duration::hours((count - i) as i64));
                    }
                }
                serde_json::to_vec(&data).ok()
            })
        });
        let app = router(service(fetch).await).await;
        let (_, body) = request(&app, "localhost").await;
        let gb = body["zones"]
            .as_array()
            .unwrap()
            .iter()
            .find(|z| z["id"] == "GB")
            .unwrap();
        // £80 at 0.8 pounds per euro.
        assert_eq!(gb["price"]["value"], 100.0);
        assert_eq!(gb["source"], "neso");
        assert!(gb["note"].as_str().unwrap().contains("day-ahead"));
        let border = |a: &str, b: &str| {
            body["borders"]
                .as_array()
                .unwrap()
                .iter()
                .find(|x| x["a"] == a && x["b"] == b)
                .unwrap()
                .clone()
        };
        // Three links into GB, and one out of GB to the Netherlands.
        assert_eq!(border("FR", "GB")["flow"]["mw"], 300.0);
        assert_eq!(border("GB", "NL")["flow"]["mw"], -100.0);
        assert_eq!(border("GB", "NL")["flow"]["source"], "elexon");
    }

    #[tokio::test]
    async fn moldova_price_withheld_but_central_bank_rate_available() {
        let app = router(service(fake(Arc::default())).await).await;
        let (_, body) = request(&app, "localhost").await;
        let zones = body["zones"].as_array().unwrap();
        let zone = |id: &str| zones.iter().find(|z| z["id"] == id).unwrap();
        assert!(zone("MD")["price"].is_null());
        assert!(zone("MD")["source"].is_null());
        assert_eq!(zone("UA")["status"], "none");
        assert!(!body["sources"].to_string().contains("OPEM"));
        // Exchange rates are sources of their own.
        let rates = body["rates"].as_array().unwrap();
        let seen = rates.iter().map(|r| r["currency"].as_str().unwrap());
        assert_eq!(seen.collect::<Vec<_>>(), ["GBP", "SEK", "MDL", "ISK"]);
        assert_eq!(rates[1]["per_euro"], 11.25);
        assert!(
            rates[1]["source"]
                .to_string()
                .contains("European Central Bank")
        );
        assert_eq!(rates[2]["per_euro"], 20.0);
        let today = Utc::now().with_timezone(&chrono_tz::Europe::Chisinau);
        assert_eq!(rates[2]["date"], today.date_naive().to_string());
        let source = rates[2]["source"].to_string();
        assert!(source.contains("National Bank of Moldova"));
    }

    #[tokio::test]
    async fn sek_rates_are_collected_and_stored_without_a_price_source_or_key() {
        use crate::store::Measure;
        let calls = Arc::new(AtomicUsize::new(0));
        let fetch: Fetch = {
            let calls = calls.clone();
            Arc::new(move |url| {
                let n = calls.fetch_add(1, Ordering::SeqCst);
                // A failed refresh must retain the authentic earlier rate and
                // use the ordinary retry policy, not erase or fabricate it.
                let body = if n == 1 {
                    None
                } else {
                    super::super::rates::fake(&url)
                };
                Box::pin(async move { body })
            })
        };
        let collector = service(fetch).await;
        let spec = collector
            .specs
            .iter()
            .find(|s| s.id.name == super::super::rates::SEK.series)
            .unwrap();
        assert_eq!(spec.group, Group::Rate);
        assert_eq!(spec.area, Area::Currency("SEK".into()));
        assert_eq!(spec.key(false).unit, "SEK/EUR");
        assert_eq!(spec.since, Some(super::super::rates::ECB_SINCE));
        assert_eq!(spec.refresh(), Duration::hours(1));
        assert!(!collector.refresh(spec).await);
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        assert!(collector.refresh(spec).await);
        {
            let cache = collector.current().await;
            let entry = &cache.entries[&spec.id];
            assert_eq!(entry.status(), Status::Stale);
            assert_eq!(entry.values().last().unwrap().value, 11.25);
            let due = entry.due.unwrap() - Utc::now();
            assert!(due > Duration::minutes(4) && due <= Duration::minutes(5));
        }
        assert!(!collector.refresh(spec).await);
        assert_eq!(calls.load(Ordering::SeqCst), 3);
        assert_eq!(
            collector.current().await.entries[&spec.id].status(),
            Status::Ok
        );
        let area = Area::Currency("SEK".into());
        // January 1 is a TARGET closing day; the first real fixture quote
        // is on the next working day.
        let from: DateTime<Utc> = "2025-01-02T00:00:00Z".parse().unwrap();
        let to = from + Duration::days(1);
        let stored = collector
            .store
            .read(Measure::ExchangeRate, &area, from, to)
            .await
            .unwrap();
        assert_eq!(stored.len(), 1);
        assert_eq!(
            (stored[0].source.as_str(), stored[0].unit.as_str()),
            ("ecb", "SEK/EUR")
        );
        assert_eq!(stored[0].values[0].value, 11.25);
        // Need no reread or future day's quote to browse this historical rate.
        let before = snapshot(&collector, None, Some(from), true).await.unwrap();
        assert!(before.rates.iter().all(|r| r.currency != "SEK"));
        let past = snapshot(&collector, None, Some(to), true).await.unwrap();
        let rate = past.rates.iter().find(|r| r.currency == "SEK").unwrap();
        assert_eq!(rate.per_euro, 11.25);
        assert_eq!(rate.date.to_string(), "2025-01-02");
        assert!(rate.source.attribution.contains("European Central Bank"));
        assert_eq!(
            calls.load(Ordering::SeqCst),
            3,
            "browsing history never triggers a rate read"
        );
    }

    #[tokio::test]
    async fn sek_truncated_history_does_not_establish_a_full_coverage_receipt() {
        let calls = Arc::new(AtomicUsize::new(0));
        let fetch: Fetch = {
            let calls = calls.clone();
            Arc::new(move |url| {
                let n = calls.fetch_add(1, Ordering::SeqCst);
                let body = super::super::rates::fake(&url).map(|body| {
                    if n == 0 {
                        let csv = String::from_utf8(body).unwrap();
                        let mut lines = csv.lines();
                        let header = lines.next().unwrap();
                        let last = lines.last().unwrap();
                        format!("{header}\n{last}\n").into_bytes()
                    } else if n == 1 {
                        // A nearly complete answer missing just one ordinary
                        // working date must not certify coverage either.
                        let csv = String::from_utf8(body).unwrap();
                        let lines: Vec<_> = csv.lines().collect();
                        let missing = lines.len() / 2;
                        let mut csv = lines
                            .into_iter()
                            .enumerate()
                            .filter(|(i, _)| *i != missing)
                            .map(|(_, line)| line)
                            .collect::<Vec<_>>()
                            .join("\n");
                        csv.push('\n');
                        csv.into_bytes()
                    } else {
                        body
                    }
                });
                Box::pin(async move { body })
            })
        };
        let collector = service(fetch).await;
        let spec = collector
            .specs
            .iter()
            .find(|s| s.id.name == super::super::rates::SEK.series)
            .unwrap();
        // The latest actual rate is usable, but its truncated response could
        // never certify years of historic reference dates.
        assert!(collector.refresh(spec).await);
        assert!(
            collector
                .store
                .fetched(&spec.job)
                .await
                .unwrap()
                .unwrap()
                .covered
                .is_none()
        );
        assert_eq!(
            collector.current().await.entries[&spec.id].values().len(),
            1
        );
        assert!(collector.refresh(spec).await);
        assert!(
            collector
                .store
                .fetched(&spec.job)
                .await
                .unwrap()
                .unwrap()
                .covered
                .is_none()
        );
        assert!(!collector.refresh(spec).await);
        let receipt = collector.store.fetched(&spec.job).await.unwrap().unwrap();
        let (from, _) = receipt.covered.unwrap();
        assert_eq!(from.date_naive(), super::super::rates::ECB_SINCE);
        assert_eq!(calls.load(Ordering::SeqCst), 3);
    }

    #[tokio::test]
    async fn iceland_has_a_price_and_all_of_its_history() {
        let collector = service(fake(Arc::default())).await;
        read_all(&collector).await;
        let area = Area::Zone("IS".into());
        let long_ago = "2025-03-12T00:00:00Z".parse().unwrap();
        let day = long_ago + Duration::days(1);
        let price = crate::store::Measure::DayAheadPrice;
        let stored = collector.store.read(price, &area, long_ago, day).await;
        let stored = stored.unwrap();
        // As it was set, in ISK.
        assert_eq!(
            (stored[0].unit.as_str(), stored[0].values.len()),
            ("ISK/MWh", 24)
        );
        assert_eq!(stored[0].values[0].value, 2000.0);
        let price = |view: Snapshot| {
            let mut zones = view.zones.into_iter();
            let zone = zones.find(|z| z.id == "IS").unwrap();
            (zone.price.unwrap().value, zone.source, zone.note.unwrap())
        };
        // 3000 ISK at 100 per euro.
        let (value, source, note) = price(snapshot(&collector, None, None, false).await.unwrap());
        assert_eq!((value, source), (30.0, Some("elma")));
        assert!(note.contains("3000.00 ISK at 100.0000 ISK/€"), "{note}");
        let (value, ..) = price(
            snapshot(&collector, None, Some(long_ago), false)
                .await
                .unwrap(),
        );
        assert_eq!(value, 20.0);
    }

    #[tokio::test]
    async fn turkiye_account_does_not_override_pending_review() {
        let read = async |europe: Collector| {
            let app = router(europe).await;
            let (_, body) = request(&app, "localhost").await;
            let zones = body["zones"].as_array().unwrap();
            let zone = zones.iter().find(|z| z["id"] == "TR").unwrap().clone();
            (zone, body["sources"].to_string())
        };
        let europe = async |epias| {
            let store = Store::in_memory().await.unwrap();
            collector_of(fake(Arc::default()), epias, Keys::default(), store)
        };
        let (zone, sources) = read(europe(None).await).await;
        assert_eq!(zone["status"], "none");
        assert!(!sources.contains("EPİAŞ"));
        let (zone, sources) = read(europe(Some(super::super::epias::fake())).await).await;
        assert!(zone["price"].is_null());
        assert!(zone["source"].is_null());
        assert!(!sources.contains("EPİAŞ"));
    }

    #[tokio::test]
    async fn swedish_flows_come_from_the_operators_with_their_direction() {
        let fingrid = Keys {
            fingrid: true,
            ..Keys::default()
        };
        // Only Sweden's own sources answer.
        let fetch: Fetch = Arc::new(|url| {
            let body = sources::fake(&url);
            Box::pin(async move { body })
        });
        let europe = with_keys(fetch.clone(), fingrid).await;
        read_all(&europe).await;
        let seen = async |europe: &Collector, a: &str, b: &str, at| {
            let view = snapshot(europe, None, at, false).await.unwrap();
            let mut borders = view.borders.iter();
            let flow = borders.find(|x| x.a == a && x.b == b).unwrap().flow?;
            Some((flow.mw, flow.source.unwrap(), flow.at))
        };
        let now = async |a, b| seen(&europe, a, b, None).await.unwrap();
        // Positive is `a` to `b`: 30 and 40 MW go to Finland, 7 to Denmark and
        // 100 out of the first zone of Svenska kraftnät's pairs.
        let (mw, source, measured) = now("FI", "SE_1").await;
        assert_eq!((mw, source), (-30.0, "fingrid"));
        let flow = async |a, b| {
            let (mw, source, _) = now(a, b).await;
            (mw, source)
        };
        assert_eq!(flow("FI", "SE3").await, (-40.0, "fingrid"));
        assert_eq!(flow("DK_1", "SE3").await, (-7.0, "energinet"));
        assert_eq!(flow("NO_4", "SE_1").await, (-100.0, "svk"));
        assert_eq!(flow("SE_1", "SE_2").await, (100.0, "svk"));
        // A quarter each, so not after it.
        let then = async |minutes| {
            let at = Some(measured + Duration::minutes(minutes));
            seen(&europe, "FI", "SE_1", at).await.map(|(mw, ..)| mw)
        };
        assert_eq!((then(14).await, then(15).await), (Some(-30.0), None));

        // The same longer ago than what is in memory.
        let mut specs = europe.specs.iter();
        let own = |s: &&Spec| s.own == Some(Source::Fingrid) && s.id.entity.contains("SE1");
        let spec = specs.find(own).unwrap();
        let start = measured - Duration::days(10);
        let value = Value::new(start, start + Duration::minutes(15), 123.0);
        let answer = Answer::new(&spec.job, vec![(spec.key(false), vec![value])]);
        europe.store.save(answer, Utc::now()).await;
        let old = seen(&europe, "FI", "SE_1", Some(start)).await;
        assert_eq!(old, Some((123.0, "fingrid", start)));

        // Without the key, what is stored from Fingrid stays hidden.
        let store = europe.store.clone();
        let without = collector_of(fetch, None, Keys::default(), store);
        let without = without.restored().await;
        let shown = seen(&without, "FI", "SE_1", None).await.unwrap();
        assert_eq!((shown.0, shown.1), (-100.0, "svk"));
        assert_eq!(seen(&without, "FI", "SE_1", Some(start)).await, None);
    }

    #[tokio::test]
    async fn an_old_flow_is_not_shown_as_the_latest() {
        let europe = service(fake(Arc::default())).await;
        let now = Utc::now();
        let mut cache = Cache::default();
        let start = now - Duration::days(2);
        let old = || Entry {
            values: Some(vec![Value::new(start, start + Duration::hours(1), 1.0)]),
            ..Entry::default()
        };
        // North Macedonia's production is as old as this just before the next day of it.
        cache.entries.insert(
            SeriesId {
                entity: "border:GR~MK".into(),
                name: FLOW.into(),
            },
            old(),
        );
        let shown = super::view(&europe, &cache, Some("MK"), now, None);
        let with_values = |f: &&FlowSeries| !f.points.is_empty();
        assert_eq!(shown.flow_series.iter().filter(with_values).count(), 1);
        cache.entries.insert(
            SeriesId {
                entity: "border:DE-LU~FR".into(),
                name: FLOW.into(),
            },
            old(),
        );
        let view = view(&europe, &cache, Some("FR"), now, None);
        assert!(view.borders.iter().all(|b| b.flow.is_none()));
        // Each of the zone's borders once, also without values in the window.
        let borders = view.borders.iter();
        let own = borders.filter(|b| b.a == "FR" || b.b == "FR").count();
        assert_eq!(view.flow_series.len(), own);
        assert!(view.flow_series.iter().all(|f| f.points.is_empty()));
    }

    #[tokio::test]
    async fn stored_only_historical_route_does_not_schedule_a_missing_flow() {
        let calls = Arc::new(AtomicUsize::new(0));
        let europe = Arc::new(service(fake(calls.clone())).await);
        let now = DateTime::from_timestamp(Utc::now().timestamp(), 0).unwrap();
        let at = now - Duration::hours(38);
        // The link answered recently but its earlier interval is missing.
        let spec = europe.specs.iter().find(|s| s.id.name == FLOW).unwrap();
        let id = spec.id.clone();
        let price = europe
            .specs
            .iter()
            .find(|s| s.group == Group::Price && s.id.entity == "FR")
            .unwrap();
        europe
            .store
            .save(
                Answer {
                    covers: Some((now - Duration::hours(36), now)),
                    ..Answer::new(
                        &spec.job,
                        vec![(
                            spec.key(false),
                            vec![Value::new(now - Duration::hours(1), now, 7.)],
                        )],
                    )
                },
                now,
            )
            .await;
        europe
            .store
            .save(
                Answer::new(
                    &price.job,
                    vec![(
                        price.key(false),
                        vec![Value::new(at, at + Duration::hours(1), -5.)],
                    )],
                ),
                now,
            )
            .await;
        let flow = europe.stored(spec, now).await.unwrap();
        let price_entry = europe.stored(price, now).await.unwrap();
        let due = flow.due;
        assert!(due.is_some_and(|t| t > now));
        let count = {
            let mut cache = europe.cache.lock().await;
            cache.entries.insert(id.clone(), flow);
            cache.entries.insert(price.id.clone(), price_entry);
            cache.entries.len()
        };
        let measured = at - Duration::seconds(5);
        frequency_history::save(
            &europe.store,
            "NSA",
            "rebase-svk",
            &[Value::new(measured, measured + Duration::seconds(1), 50.03)],
            now,
        )
        .await;
        let app = super::router(europe.clone());
        let read = async |stored_only: &str| {
            let uri = format!(
                "/api/v1/live/europe?zone=FR&at={}{}",
                super::super::net::iso(at),
                stored_only
            );
            let request = Request::get(uri)
                .header(header::HOST, "localhost")
                .body(Body::empty())
                .unwrap();
            let response = app.clone().oneshot(request).await.unwrap();
            assert_eq!(response.status(), StatusCode::OK);
            assert_eq!(response.headers()[header::CACHE_CONTROL], "no-store");
            serde_json::from_slice::<Json_>(
                &axum::body::to_bytes(response.into_body(), 1 << 21)
                    .await
                    .unwrap(),
            )
            .unwrap()
        };
        let index = europe
            .catalog
            .borders
            .iter()
            .position(|b| b.entity == id.entity)
            .unwrap();
        let frame = read("&stored_only=true").await;
        assert_eq!(frame["at"], super::super::net::iso(at));
        assert_eq!(
            frame["zones"]
                .as_array()
                .unwrap()
                .iter()
                .find(|z| z["id"] == "FR")
                .unwrap()["price"]["value"],
            -5.
        );
        assert_eq!(
            frame["historical_frequency"]["areas"][0]["sample"]["hz"],
            50.03
        );
        assert!(frame["borders"][index]["flow"].is_null());
        assert_eq!(frame["borders"][index]["flow_status"], "ok");
        {
            let cache = europe.cache.lock().await;
            assert_eq!(
                cache.entries.len(),
                count,
                "must not create missing entries"
            );
            let entry = &cache.entries[&id];
            assert_eq!(entry.due, due);
            assert!(entry.requested.is_none() && !entry.awaited && !entry.reading);
        }
        // The normal map request keeps its original behaviour.
        let map = read("").await;
        assert_eq!(map["borders"][index]["flow_status"], "pending");
        {
            let cache = europe.cache.lock().await;
            let entry = &cache.entries[&id];
            assert!(entry.due.is_some_and(|t| t <= Utc::now()));
            assert_eq!(entry.requested, Some(at));
            assert!(entry.awaited && !entry.reading);
        }
        assert_eq!(calls.load(Ordering::SeqCst), 0);
    }

    #[tokio::test]
    async fn a_gap_reopens_a_settled_flow_and_is_filled_by_the_collector() {
        let calls = Arc::new(AtomicUsize::new(0));
        let europe = service(fake(calls.clone())).await;
        let spec = europe.specs.iter().find(|s| s.id.name == FLOW).unwrap();
        let now = Utc::now();
        let at = now - Duration::hours(38);
        let id = spec.id.clone();
        let job = spec.job.clone();
        europe
            .store
            .save(
                Answer {
                    covers: Some((now - Duration::hours(36), now)),
                    ..Answer::new(
                        &job,
                        vec![(
                            spec.key(false),
                            vec![Value::new(now - Duration::hours(1), now, 7.0)],
                        )],
                    )
                },
                now,
            )
            .await;
        let entry = europe.stored(spec, now).await.unwrap();
        europe.cache.lock().await.entries.insert(id.clone(), entry);
        let index = europe
            .catalog
            .borders
            .iter()
            .position(|b| b.entity == id.entity)
            .unwrap();
        let view = snapshot(&europe, None, Some(at), false).await.unwrap();
        assert_eq!(view.borders[index].flow_status, Status::Pending);
        assert_eq!(view.progress.read, 0);
        {
            let cache = europe.cache.lock().await;
            assert!(cache.entries[&id].due.unwrap() <= Utc::now());
            assert_ne!(europe.due(&cache, now).unwrap().id, id);
            assert_eq!(cache.entries[&id].requested, Some(at));
        }
        europe.refresh(spec).await;
        let view = snapshot(&europe, None, Some(at), false).await.unwrap();
        assert_eq!(view.borders[index].flow.unwrap().mw, 30.0);
        assert_eq!(view.progress.read, 1);
        let older = now - Duration::hours(60);
        snapshot(&europe, None, Some(older), false).await.unwrap();
        assert_eq!(
            europe.cache.lock().await.entries[&id].requested,
            Some(older)
        );
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        europe.refresh(spec).await;
        snapshot(&europe, None, Some(older), false).await.unwrap();
        assert!(europe.cache.lock().await.entries[&id].requested.is_none());
    }

    #[tokio::test]
    async fn earlier_values_are_kept_and_shown_only_for_their_own_time() {
        // To the second, as they are stored.
        let now = DateTime::from_timestamp(Utc::now().timestamp(), 0).unwrap();
        let hour = |back: i64, value| {
            let start = now - Duration::hours(back);
            Value::new(start, start + Duration::hours(1), value)
        };
        let europe = with_keys(fake(Arc::default()), ENTSOE).await;
        let mut specs = europe.specs.iter();
        let id = "border:DE-LU~FR";
        let spec = specs
            .find(|s| s.id.entity == id && s.id.name == FLOW)
            .unwrap();
        let save = async |values, direct| {
            let answer = Answer {
                covers: Some((now - Duration::hours(36), now)),
                ..Answer::new(&spec.job, vec![(spec.key(direct), values)])
            };
            europe.store.save(answer, now).await;
        };
        save(vec![hour(300, 1.0), hour(30, 2.0), hour(3, 3.0)], false).await;
        save(vec![hour(3, 4.0), hour(2, 5.0)], true).await;
        let entry = europe.stored(spec, now).await.unwrap();
        let kept: Vec<f64> = entry.values.iter().flatten().map(|v| v.value).collect();
        // ENTSO-E's own come before the Grid API's for the same hour.
        assert_eq!(kept, [2.0, 4.0, 5.0]);
        assert_eq!(entry.sources, ["entsoe", "rebase-entsoe"]);
        assert_eq!(entry.lookback(spec, now), Duration::hours(36));
        let later = now + Duration::hours(10);
        assert_eq!(entry.lookback(spec, later), Duration::hours(46));
        let first = Entry::default().lookback(spec, now);
        assert_eq!(first, Duration::days(KEPT_DAYS));

        let mut cache = europe.cache.lock().await;
        cache.entries.insert(spec.id.clone(), entry);
        drop(cache);
        let flow = async |at| {
            let view = snapshot(&europe, None, Some(at), false).await.unwrap();
            view.borders.iter().find_map(|b| b.flow.map(|f| f.mw))
        };
        assert_eq!(flow(now - Duration::minutes(150)).await, Some(4.0));
        let at = now - Duration::minutes(29 * 60 + 30);
        assert_eq!(flow(at).await, Some(2.0));
        // Nothing covers this hour, so nothing is shown.
        assert_eq!(flow(now - Duration::hours(10)).await, None);
        // Longer ago than what is in memory.
        let at = now - Duration::minutes(299 * 60 + 30);
        assert_eq!(flow(at).await, Some(1.0));
        assert_eq!(flow(now - Duration::hours(298)).await, None);
    }

    #[tokio::test]
    async fn entsoe_is_read_first_and_the_grid_api_fills_in() {
        let service = with_keys(with_platform(Arc::default()), ENTSOE).await;
        let app = router(service).await;
        let (_, body) = request(&app, "localhost").await;
        assert_eq!(body["progress"]["read"], body["progress"]["total"]);
        assert_eq!(body["progress"]["failed"], 0);
        let find = |list: &str, keys: &[(&str, &str)]| {
            let list = body[list].as_array().unwrap();
            list.iter()
                .find(|x| keys.iter().all(|(k, v)| x[k] == *v))
                .unwrap()
                .clone()
        };
        // Direct where ENTSO-E has it, the Grid API where it has nothing.
        assert_eq!(find("zones", &[("id", "FR")])["price"]["value"], 77.0);
        assert_eq!(find("zones", &[("id", "ES")])["price"]["value"], 30.0);
        // 5000 UAH at 50 per euro.
        assert_eq!(find("zones", &[("id", "UA")])["price"]["value"], 100.0);
        // Austria's flows with Germany are filed under the country.
        assert_eq!(
            find("borders", &[("a", "AT"), ("b", "DE_LU")])["flow"]["mw"],
            300.0
        );
        // Litgrid's NTC, through the Grid API.
        let baltic = find("borders", &[("a", "LT"), ("b", "PL")]);
        assert_eq!(baltic["capacity_kind"], "ntc");
        assert_eq!(baltic["capacity_now"]["a_to_b"], 10.0);
        assert!(body["sources"].to_string().contains("Litgrid"));
        // Only ENTSO-E has Cyprus, and it has nothing here.
        assert_eq!(find("zones", &[("id", "CY")])["status"], "unavailable");
        // France is `b`: 100 MW towards it, 500 MW out of it.
        let flow = find("borders", &[("a", "DE_LU"), ("b", "FR")]);
        assert_eq!(flow["flow"]["mw"], -400.0);
        // Estonia to Latvia has no NTC, only what the auction is offered.
        let baltic = find("borders", &[("a", "EE"), ("b", "LV")]);
        assert_eq!(baltic["capacity_kind"], "offered");
        assert_eq!(baltic["capacity_now"]["a_to_b"], 900.0);
        assert!(baltic["capacity_now"]["b_to_a"].is_null());
        let sources = body["sources"].to_string();
        assert!(sources.contains("ENTSO-E Transparency Platform. Private"));
        assert!(sources.contains("via Rebase Grid API"));
    }

    #[tokio::test]
    async fn foreign_host_is_refused_without_upstream_calls() {
        let calls = Arc::new(AtomicUsize::new(0));
        let app = super::router(Arc::new(service(fake(calls.clone())).await));
        let (status, _) = request(&app, "attacker.example").await;
        assert_eq!(status, StatusCode::FORBIDDEN);
        assert_eq!(calls.load(Ordering::SeqCst), 0);
    }
}
