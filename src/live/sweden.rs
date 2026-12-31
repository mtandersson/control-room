//! Sweden in more detail than the map has: consumption, settled and monthly
//! figures, prices for the whole day in all four zones, and how the Swedish
//! sources are doing.
use super::catalog::{CATALOG, zone_id};
use super::choice::{Maximum, Point, Price, Used, credits};
use super::collect::{Cache, Collector, Entry, in_sweden};
use super::europe::credited;
use super::net::{Local, midnight, uncached};
use super::parse::{Day, Monthly, whole_hours};
use super::series::{Group, LOAD, Spec, own_capacity};
use super::sources::{MONTHS, SETTLED_DAYS, SOUTHWEST, Source, ZONES};
use crate::rights::Credit;
use crate::store::Status;
use axum::{Router, extract::State, response::Response, routing::get};
use chrono::{DateTime, Duration, Utc};
use chrono_tz::Europe::Stockholm;
use serde::Serialize;
use std::{collections::BTreeMap, sync::Arc};

/// A price or consumption series of a Swedish zone.
#[derive(Serialize)]
#[cfg_attr(test, derive(utoipa::ToSchema))]
#[cfg_attr(test, schema(as = LiveSeries))]
struct SeriesView {
    /// What there is to show. For a price it is `unavailable` when none applies
    /// now, even if `points` has others.
    status: Status,
    /// Provider of the values, unless a value names its own. Null when there
    /// are none.
    #[cfg_attr(test, schema(required = true))]
    source: Option<&'static str>,
    /// From the beginning of yesterday, oldest first. Empty when there are
    /// none.
    points: Vec<Point>,
}
/// Price and consumption of a Swedish zone.
#[derive(Serialize)]
#[cfg_attr(test, derive(utoipa::ToSchema))]
#[cfg_attr(test, schema(as = LiveZone))]
struct ZoneView {
    /// `SE1`, `SE2`, `SE3` or `SE4`: the market's name, not the map's `SE_1`
    /// and `SE_2`.
    id: &'static str,
    /// Day-ahead price in EUR/MWh, without tax and fees. Includes tomorrow once
    /// it is published.
    price: SeriesView,
    /// Consumption as average power in MW, whole hours only. It trails by an
    /// hour or more.
    load: SeriesView,
}
/// Settled daily consumption of a Swedish zone.
#[derive(Serialize)]
#[cfg_attr(test, derive(utoipa::ToSchema))]
struct Settlement {
    /// `SE1`, `SE2`, `SE3` or `SE4`.
    id: &'static str,
    /// How the reads of the settlement are doing.
    status: Status,
    /// The latest 90 days, oldest first. A day that is not completely settled
    /// is left out.
    days: Vec<Day>,
}
/// A connection that is published apart from its zones, and is part of the flow
/// between them.
#[derive(Serialize)]
#[cfg_attr(test, derive(utoipa::ToSchema))]
#[cfg_attr(test, schema(as = LiveLink))]
struct Link {
    /// The connection's name.
    name: &'static str,
    /// The zone at one end.
    a: &'static str,
    /// The zone at the other end.
    b: &'static str,
    /// What applies now, already part of the capacity between the zones. Null
    /// when not known.
    #[cfg_attr(test, schema(required = true))]
    capacity_now: Option<Maximum>,
}
/// Sweden in more detail than the map has.
#[derive(Serialize)]
#[cfg_attr(test, derive(utoipa::ToSchema))]
#[cfg_attr(test, schema(as = LiveSnapshot))]
pub(super) struct Snapshot {
    #[cfg_attr(test, schema(schema_with = super::api::private_live))]
    mode: &'static str,
    /// When the answer was put together.
    generated_at: DateTime<Utc>,
    /// When to ask again, in milliseconds from now. A change can come sooner;
    /// `/api/v1/live/changes` tells of it.
    next_change_ms: i64,
    /// Something has not been read for the first time yet, so an empty part may
    /// still be filled in.
    refreshing: bool,
    /// SE1–SE4, in that order.
    zones: Vec<ZoneView>,
    /// How the reads of flows from Svenska kraftnät are doing.
    flow_status: Status,
    /// How the reads from Fingrid are doing. Null when no Fingrid key is
    /// configured.
    #[cfg_attr(test, schema(required = true))]
    fingrid_status: Option<Status>,
    /// How the reads from Energinet are doing.
    energinet_status: Status,
    /// How the reads of capacity from JAO are doing.
    capacity_status: Status,
    /// Connections inside a border that have a capacity of their own.
    links: Vec<Link>,
    /// Settled daily consumption per zone, from eSett, in SE1–SE4 order.
    settlement: Vec<Settlement>,
    /// How the reads of `monthly_use` are doing.
    monthly_status: Status,
    /// The latest 13 months. Null when none has been read.
    #[cfg_attr(test, schema(required = true))]
    monthly_use: Option<Monthly>,
    /// Who is to be credited for the values in the answer, each once.
    sources: Vec<Credit>,
}

/// How the reads of a source are doing. Some of its series can be empty.
fn status_of(collector: &Collector, cache: &Cache, source: Source) -> Status {
    let own = |s: &&Spec| s.own == Some(source);
    let entries = collector.specs.iter().filter(own);
    let mut statuses = entries.map(|s| {
        cache
            .entries
            .get(&s.id)
            .map_or(Status::Pending, Entry::status)
    });
    let first = statuses.next().unwrap_or(Status::Unavailable);
    if first == Status::Unavailable {
        return statuses.find(|&s| s != first).unwrap_or(first);
    }
    first
}

/// GWh per month and zone, the newest months only.
fn monthly(cache: &Cache) -> Option<Monthly> {
    let mut months: BTreeMap<String, [Option<f64>; 4]> = BTreeMap::new();
    for (i, zone) in ZONES.into_iter().enumerate() {
        let entry = cache.get(&format!("SE-{zone}"), Source::Scb.id());
        for v in entry.into_iter().flat_map(|e| e.values()) {
            let label = v.start.with_timezone(&Stockholm).format("%YM%m");
            months.entry(label.to_string()).or_default()[i] = Some(v.value);
        }
    }
    let mut monthly = Monthly::default();
    let skipped = months.len().saturating_sub(MONTHS);
    for (label, gwh) in months.into_iter().skip(skipped) {
        monthly.months.push(label);
        for (all, value) in monthly.gwh.iter_mut().zip(gwh) {
            all.push(value);
        }
    }
    (!monthly.months.is_empty()).then_some(monthly)
}

fn southwest(cache: &Cache, now: DateTime<Utc>, used: &mut Vec<Used>) -> Option<Maximum> {
    let (a, b) = SOUTHWEST;
    let mut towards = |from: &str, to: &str| {
        let id = zone_id(from).zip(zone_id(to));
        let (from, to) = id.expect("the link's ends have ids");
        let entry = cache.entries.get(&own_capacity(from, to))?;
        let mut values = entry.values().iter();
        let running = values.find(|v| v.start <= now && now < v.end)?;
        used.extend(credits(Some(entry), Group::Capacity));
        Some((running.start, running.value))
    };
    let (there, back) = (towards(a, b), towards(b, a));
    Some(Maximum {
        at: there.or(back)?.0,
        a_to_b: there.map(|(_, mw)| mw),
        b_to_a: back.map(|(_, mw)| mw),
    })
}

fn view(collector: &Collector, cache: &Cache, now: DateTime<Utc>) -> Snapshot {
    // Consumption trails by more than an hour, so just after midnight the
    // newest values still belong to yesterday.
    let today = now.with_timezone(&Stockholm).date_naive();
    let from = midnight(today - Duration::days(1));
    let shown = |p: &Point| p.value.end > from;
    let mut used: Vec<Used> = Vec::new();
    let mut zones = Vec::new();
    let mut settlement = Vec::new();
    for id in ZONES {
        let entity = format!("SE-{id}");
        let zone = CATALOG.zones.iter().find(|z| z.entity == entity);
        let zone = zone.expect("Swedish zones are on the map");
        let price = Price::of(zone, cache, collector.keys, now).expect("they have a price");
        let load = cache.get(&entity, LOAD);
        used.extend(price.used);
        used.extend(credits(load, Group::Load));
        let points = load.map_or(&[][..], |e| whole_hours(e.values()));
        zones.push(ZoneView {
            id,
            price: SeriesView {
                status: price.status,
                source: (!price.series.is_empty()).then_some("entsoe"),
                points: price.series.into_iter().filter(shown).collect(),
            },
            load: SeriesView {
                status: load.map_or(Status::Pending, Entry::status),
                source: load.and_then(|e| e.sources.first().copied()),
                points: points.iter().map(|&v| v.into()).filter(shown).collect(),
            },
        });
        let settled = cache.get(&entity, Source::Esett.id());
        used.extend(credits(settled, Group::Settlement));
        let since = now - Duration::days(SETTLED_DAYS);
        let days = settled.into_iter().flat_map(|e| e.values());
        let days = days.filter(|v| v.end > since).map(|v| Day {
            date: v.start.with_timezone(&Stockholm).date_naive(),
            gwh: v.value,
        });
        settlement.push(Settlement {
            id,
            status: settled.map_or(Status::Pending, Entry::status),
            days: days.collect(),
        });
        let monthly = cache.get(&entity, Source::Scb.id());
        used.extend(credits(monthly, Group::Monthly));
    }
    let status = |source| status_of(collector, cache, source);
    let read = |s: &Spec| cache.entries.get(&s.id).is_some_and(Entry::answered);
    let links = vec![Link {
        name: "SouthWest Link",
        a: "SE3",
        b: "SE4",
        capacity_now: southwest(cache, now, &mut used),
    }];
    let refreshing = collector.specs.iter().any(|s| s.first && !read(s));
    let next = collector.next_change(cache, now, in_sweden, refreshing, false);
    Snapshot {
        next_change_ms: next.num_milliseconds(),
        mode: "private-live",
        generated_at: now,
        refreshing,
        zones,
        flow_status: status(Source::Svk),
        fingrid_status: collector.keys.fingrid.then(|| status(Source::Fingrid)),
        energinet_status: status(Source::Energinet),
        capacity_status: status(Source::Jao),
        links,
        settlement,
        monthly_status: status(Source::Scb),
        monthly_use: monthly(cache),
        sources: credited(used),
    }
}

/// Get Sweden in more detail
///
/// Price and consumption of SE1–SE4 today and yesterday, and tomorrow's prices
/// once published, settled and monthly consumption, and how each Swedish source
/// is doing. The answer is what has already been collected, so it is quick and
/// an empty part has a status that says why.
#[cfg_attr(test, utoipa::path(
    get,
    path = "/api/v1/live/se",
    operation_id = "getSweden",
    responses(
        (status = 200, description = "Successful response", body = Snapshot, content_type = "application/json", headers(("Cache-Control" = String, description = "no-store"))),
        crate::error::responses::Denied,
    )
))]
async fn sweden(_: Local, State(collector): State<Arc<Collector>>) -> Response {
    let snapshot = view(&collector, &*collector.current().await, Utc::now());
    uncached(snapshot)
}

pub(super) fn router(collector: Arc<Collector>) -> Router {
    Router::new()
        .route("/api/v1/live/se", get(sweden))
        .with_state(collector)
}

#[cfg(test)]
pub(super) fn openapi() -> utoipa::openapi::OpenApi {
    #[derive(utoipa::OpenApi)]
    #[openapi(paths(sweden))]
    struct Api;
    <Api as utoipa::OpenApi>::openapi()
}

#[cfg(test)]
mod tests {
    use super::super::collect::tests::{fake, read_all, service, with_keys};
    use super::super::net::{Fetch, iso, no_fetch};
    use super::super::series::Keys;
    use super::*;
    use axum::http::{StatusCode, header};
    use axum::{body::Body, http::Request};
    use chrono::DurationRound;
    use serde_json::{Value, json};
    use tower::ServiceExt;

    async fn get(collector: Arc<Collector>, host: &str) -> (StatusCode, Value) {
        let request = Request::get("/api/v1/live/se")
            .header(header::HOST, host)
            .body(Body::empty())
            .unwrap();
        let response = super::router(collector).oneshot(request).await.unwrap();
        let status = response.status();
        let bytes = axum::body::to_bytes(response.into_body(), 1 << 21)
            .await
            .unwrap();
        (status, serde_json::from_slice(&bytes).unwrap_or_default())
    }

    #[tokio::test]
    async fn all_swedish_figures_are_there_with_their_state() {
        let collector = Arc::new(service(fake(Arc::default())).await);
        let (_, before) = get(collector.clone(), "localhost").await;
        assert_eq!(before["refreshing"], true);
        assert_eq!(before["monthly_status"], "pending");
        assert!(before["monthly_use"].is_null());

        read_all(&collector).await;
        let (status, body) = get(collector, "localhost").await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["refreshing"], false);
        for state in [
            "flow_status",
            "energinet_status",
            "capacity_status",
            "monthly_status",
        ] {
            assert_eq!(body[state], "ok", "{state}");
        }
        assert!(body["fingrid_status"].is_null());
        for (i, zone) in ZONES.iter().enumerate() {
            let found = &body["zones"][i];
            assert_eq!(found["id"], *zone);
            assert_eq!(found["price"]["status"], "ok");
            assert_eq!(found["load"]["source"], "rebase-entsoe");
            assert_eq!(found["load"]["points"][0]["value"], 30.0);
            let days = body["settlement"][i]["days"].as_array().unwrap();
            // Whole days only, and the clocks may change among them.
            assert!((89..=90).contains(&days.len()), "{}", days.len());
            let newest = [2.0, 4.0, 6.0, 8.0][i];
            assert_eq!(body["monthly_use"]["gwh"][i][1], newest);
        }
        // Part of what the pair can carry, and in neither direction the same.
        let link = &body["links"][0]["capacity_now"];
        assert_eq!(
            (&link["a_to_b"], &link["b_to_a"]),
            (&json!(1000.0), &json!(2000.0))
        );
        let sources = body["sources"].to_string();
        for source in ["eSett", "Statist", "JAO"] {
            assert!(sources.contains(source), "{source}: {sources}");
        }
    }

    #[tokio::test]
    async fn consumption_ends_with_the_last_whole_hour() {
        let all = fake(Arc::default());
        let fetch: Fetch = Arc::new(move |url| {
            if !url.path().contains(LOAD) {
                return all(url);
            }
            // A whole hour, and three quarters that are far too high.
            let hour = Utc::now().duration_trunc(Duration::hours(1)).unwrap();
            let rows = [-4, -3, -2, -1, 0, 1, 2].map(|quarter| {
                let at = iso(hour - Duration::hours(1) + Duration::minutes(15) * quarter);
                json!({"valid_time": at, "value": if quarter < 0 { 40.0 } else { 400.0 }})
            });
            let entity = url.path().split('/').nth(4).unwrap();
            let body = json!({"entity":entity,"name":LOAD,"provider":"entsoe","unit":"MW",
                "resolution":"PT15M","points":rows});
            Box::pin(async move { Some(serde_json::to_vec(&body).unwrap()) })
        });
        let collector = service(fetch).await;
        read_all(&collector).await;
        let (_, body) = get(Arc::new(collector), "localhost").await;
        let points = body["zones"][0]["load"]["points"].as_array().unwrap();
        assert_eq!(points.len(), 4);
        assert!(points.iter().all(|p| p["value"] == 40.0));
    }

    #[tokio::test]
    async fn a_source_that_fails_says_so_and_holds_up_nothing() {
        let keys = Keys {
            fingrid: true,
            ..Keys::default()
        };
        let collector = with_keys(no_fetch(), keys).await;
        read_all(&collector).await;
        let (_, body) = get(Arc::new(collector), "localhost").await;
        assert_eq!(body["refreshing"], false);
        assert_eq!(body["fingrid_status"], "unavailable");
        assert_eq!(body["zones"][0]["price"]["status"], "unavailable");
        assert!(body["zones"][0]["price"]["source"].is_null());
        assert!(body["links"][0]["capacity_now"].is_null());
        assert_eq!(body["sources"], json!([]));
    }

    #[tokio::test]
    async fn after_the_review_everything_is_unavailable_and_nobody_waits() {
        let collector = service(fake(Arc::default())).await;
        read_all(&collector).await;
        let cache = collector.withheld();
        let body = json!(view(&collector, &cache, Utc::now()));
        assert_eq!(body["refreshing"], false);
        assert_eq!(body["flow_status"], "unavailable");
        assert_eq!(body["zones"][0]["load"]["status"], "unavailable");
        assert_eq!(body["zones"][0]["price"]["points"], json!([]));
        assert_eq!(body["sources"], json!([]));
        let progress = collector.progress(&cache);
        assert_eq!(progress.read, progress.total);
    }

    #[tokio::test]
    async fn foreign_host_is_refused() {
        let collector = Arc::new(service(no_fetch()).await);
        for host in ["attacker.example", "127.0.0.1.attacker.example:8080"] {
            let (status, _) = get(collector.clone(), host).await;
            assert_eq!(status, StatusCode::FORBIDDEN);
        }
    }
}
