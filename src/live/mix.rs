//! Monthly electricity production per type: eSett's settled values for the
//! Nordic bidding zones, Eurostat's official statistics for whole countries.
//! Energy over a month, kept apart from the momentary power in `power`.
use super::catalog::{grid_entity, zone_id};
use super::net::{Fetch, Local, allowed_in, midnight, uncached, url};
use crate::error::{ApiError, Query};
use crate::rights::Credit;
use crate::rights::private_live::PRIVATE_LIVE_POWER_SCOPE;
use crate::store::{Answer, Area, Fetched, Key, Measure, Status, Store, Value};
use axum::{Router, extract::State, response::Response, routing::get};
use chrono::{DateTime, Duration, Months, NaiveDate, NaiveDateTime, Utc};
use chrono_tz::Europe::Stockholm;
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, sync::Arc};
use tokio::sync::Mutex;

const ESETT: &str = "https://api.opendata.esett.com/EXP16/Aggregate";
const EUROSTAT: &str =
    "https://ec.europa.eu/eurostat/api/dissemination/statistics/1.0/data/nrg_cb_pem";
/// Both sources change at most daily.
const TTL: Duration = Duration::days(1);
const RETRY: Duration = Duration::minutes(5);
/// eSett returns a running month as if it were whole, and settlement is final
/// after 13 days. A month is left out until then.
const SETTLED_AFTER: i64 = 14;
/// Rounding between a published total and its parts.
const TOLERANCE: f64 = 0.005;

/// Rebase Grid entity and eSett market balance area. Danish zones are missing
/// because eSett has only their total.
const SETTLED: [(&str, &str); 10] = [
    ("SE-SE1", "10Y1001A1001A44P"),
    ("SE-SE2", "10Y1001A1001A45N"),
    ("SE-SE3", "10Y1001A1001A46L"),
    ("SE-SE4", "10Y1001A1001A47J"),
    ("NO-NO1", "10YNO_1________2"),
    ("NO-NO2", "10YNO_2________T"),
    ("NO-NO3", "10YNO_3________J"),
    ("NO-NO4", "10YNO_4________9"),
    ("NO-NO5", "10Y1001A1001A48H"),
    ("FI", "10YFI_1________U"),
];
/// Eurostat fuel codes. Together they make up `TOTAL`.
const FUELS: [(&str, &str); 12] = [
    ("N9000", "nuclear"),
    ("RA100", "hydro"),
    ("RA300", "wind"),
    ("RA400", "solar"),
    ("RA200", "geothermal"),
    ("RA500_5160", "other_renewable"),
    ("CF_R", "biomass"),
    ("C0000", "coal"),
    ("G3000", "gas"),
    ("O4000XBIO", "oil"),
    ("CF_NR_OTH", "other_fuel"),
    ("X9900", "other"),
];
const BURNED: [&str; 5] = ["biomass", "coal", "gas", "oil", "other_fuel"];

/// Eurostat's code for the country a zone belongs to.
fn country(entity: &str) -> &str {
    match entity {
        "GB" => "UK",
        "GR" => "EL",
        "SEM" => "IE",
        _ => entity.split('-').next().unwrap_or(entity),
    }
}

/// What the statistics are about.
///
/// - `zone`: the bidding zone itself.
/// - `country`: the country it belongs to. For `DE_LU` that is Germany without
///   Luxembourg, and for `IE_SEM` Ireland without Northern Ireland.
#[derive(Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[cfg_attr(test, derive(utoipa::ToSchema))]
#[serde(rename_all = "lowercase")]
#[cfg_attr(test, schema(as = MixLevel))]
enum Level {
    Zone,
    Country,
}

/// Production of one calendar month.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[cfg_attr(test, derive(utoipa::ToSchema))]
#[cfg_attr(test, schema(as = MixMonth))]
struct Month {
    /// `YYYY-MM`, a calendar month in the area's own statistics.
    month: String,
    /// The source marks at least one value as estimated or provisional.
    estimated: bool,
    /// Net production in GWh per type, such as `hydro` or `wind`. A type that
    /// is not reported, or that is zero throughout, is left out. `thermal` is
    /// what was burned that no fuel accounts for, or all of it where fuels are
    /// not told apart, and `unspecified` the part of the total that no type
    /// accounts for.
    gwh: BTreeMap<String, f64>,
}
impl Month {
    /// Production in the total that no type accounts for is shown as its own.
    fn account_for(&mut self, total: f64, kind: &str, parts: impl Fn(&str) -> bool) {
        let known: f64 = self
            .gwh
            .iter()
            .filter(|(k, _)| parts(k))
            .map(|(_, v)| v)
            .sum();
        if total - known > (total * TOLERANCE).max(1.0) {
            self.gwh.insert(kind.to_owned(), total - known);
        }
    }
}

/// Drops types that never produced anything, which sources report as zero.
fn tidy(mut months: Vec<Month>) -> Vec<Month> {
    let used: std::collections::BTreeSet<String> = months
        .iter()
        .flat_map(|m| m.gwh.iter().filter(|(_, v)| **v != 0.0))
        .map(|(k, _)| k.clone())
        .collect();
    for month in &mut months {
        month.gwh.retain(|kind, _| used.contains(kind));
    }
    months
}

/// eSett answers with the market name of the area it was asked for by code.
fn market_name(mba: &str) -> Option<&'static str> {
    let (entity, _) = SETTLED.iter().find(|(_, code)| *code == mba)?;
    entity.rsplit('-').next()
}

/// The month that starts on `first`, in Swedish market time.
pub(super) fn month(first: NaiveDate) -> Option<(DateTime<Utc>, DateTime<Utc>)> {
    let next = first.checked_add_months(Months::new(1))?;
    Some((midnight(first), midnight(next)))
}

fn settled(bytes: &[u8], zone: &str, now: DateTime<Utc>) -> Option<Vec<Month>> {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Row {
        timestamp: NaiveDateTime,
        mba: String,
        total: Option<f64>,
        nuclear: Option<f64>,
        hydro: Option<f64>,
        wind: Option<f64>,
        wind_offshore: Option<f64>,
        solar: Option<f64>,
        thermal: Option<f64>,
        energy_storage: Option<f64>,
        other: Option<f64>,
    }
    let name = market_name(zone)?;
    let rows: Vec<Row> = serde_json::from_slice(bytes).ok()?;
    let mut months = BTreeMap::new();
    for row in rows {
        let first = row.timestamp.date();
        if row.mba != name || first.format("%d").to_string() != "01" {
            return None;
        }
        let Some(total) = row.total else { continue };
        if now < month(first)?.1 + Duration::days(SETTLED_AFTER) {
            continue;
        }
        let wind = match (row.wind, row.wind_offshore) {
            (None, None) => None,
            (land, sea) => Some(land.unwrap_or(0.0) + sea.unwrap_or(0.0)),
        };
        let gwh: BTreeMap<String, f64> = [
            ("nuclear", row.nuclear),
            ("hydro", row.hydro),
            ("wind", wind),
            ("solar", row.solar),
            ("thermal", row.thermal),
            ("storage", row.energy_storage),
            ("other", row.other),
        ]
        .into_iter()
        .filter_map(|(kind, mwh)| Some((kind.to_owned(), mwh? / 1000.0)))
        .collect();
        if !total.is_finite() || gwh.values().any(|v| !v.is_finite()) {
            return None;
        }
        let mut month = Month {
            month: first.format("%Y-%m").to_string(),
            estimated: false,
            gwh,
        };
        month.account_for(total / 1000.0, "unspecified", |_| true);
        if months.insert(first, month).is_some() {
            return None;
        }
    }
    Some(tidy(months.into_values().collect()))
}

/// Eurostat's JSON-stat: values in one sparse, row-major list.
fn eurostat(bytes: &[u8], geo: &str) -> Option<Vec<Month>> {
    #[derive(Deserialize)]
    struct Dataset {
        id: Vec<String>,
        size: Vec<usize>,
        dimension: BTreeMap<String, Dimension>,
        #[serde(default)]
        value: BTreeMap<String, Option<f64>>,
        #[serde(default)]
        status: BTreeMap<String, String>,
    }
    #[derive(Deserialize)]
    struct Dimension {
        category: Category,
    }
    #[derive(Deserialize)]
    struct Category {
        #[serde(default)]
        index: BTreeMap<String, usize>,
    }
    let set: Dataset = serde_json::from_slice(bytes).ok()?;
    if set.id != ["freq", "siec", "unit", "geo", "time"] || set.size.len() != 5 {
        return None;
    }
    let axis = |name: &str| set.dimension.get(name).map(|d| &d.category.index);
    // A country without the dataset answers with no categories at all.
    if set.value.is_empty() {
        return Some(Vec::new());
    }
    for (name, only) in [("freq", "M"), ("unit", "GWH"), ("geo", geo)] {
        let index = axis(name)?;
        if index.len() != 1 || !index.contains_key(only) {
            return None;
        }
    }
    let (fuels, times) = (axis("siec")?, axis("time")?);
    if fuels.len() != set.size[1] || times.len() != set.size[4] {
        return None;
    }
    let mut months = Vec::new();
    for (time, &t) in times {
        let first = NaiveDate::parse_from_str(&format!("{time}-01"), "%Y-%m-%d").ok()?;
        let at = |code: &str| {
            let cell = (fuels.get(code)? * times.len() + t).to_string();
            let value = (*set.value.get(&cell)?)?;
            let flags = set.status.get(&cell).map(String::as_str).unwrap_or("");
            Some((value, flags.contains(['e', 'p'])))
        };
        let Some((total, mut estimated)) = at("TOTAL") else {
            continue;
        };
        let mut gwh = BTreeMap::new();
        for (code, kind) in FUELS {
            if let Some((value, flagged)) = at(code) {
                estimated |= flagged;
                gwh.insert(kind.to_owned(), value);
            }
        }
        let mut month = Month {
            month: first.format("%Y-%m").to_string(),
            estimated,
            gwh,
        };
        // Every month before 2017, and some later ones, have the sum of
        // everything burned with some or all fuels zero or missing.
        if let Some((burned, flagged)) = at("CF") {
            month.account_for(burned, "thermal", |k| BURNED.contains(&k));
            if month.gwh.contains_key("thermal") {
                month.estimated |= flagged;
                // A zero beside an unexplained sum is not a measured zero.
                month
                    .gwh
                    .retain(|k, v| *v != 0.0 || !BURNED.contains(&k.as_str()));
            }
        }
        month.account_for(total, "unspecified", |_| true);
        months.push(month);
    }
    months.sort_by(|a, b| a.month.cmp(&b.month));
    Some(tidy(months))
}

/// One series per type, with the months as intervals.
fn to_store(months: Vec<Month>, area: &Area, source: &'static str) -> Vec<(Key, Vec<Value>)> {
    let mut kinds: BTreeMap<String, Vec<Value>> = BTreeMap::new();
    for m in months {
        let first = NaiveDate::parse_from_str(&format!("{}-01", m.month), "%Y-%m-%d");
        let Some((start, end)) = first.ok().and_then(month) else {
            continue;
        };
        for (kind, gwh) in m.gwh {
            kinds.entry(kind).or_default().push(Value {
                estimated: m.estimated,
                ..Value::new(start, end, gwh)
            });
        }
    }
    let key = |variant| Key {
        measure: Measure::MonthlyProduction,
        area: area.clone(),
        variant,
        source,
        unit: "GWh",
    };
    kinds.into_iter().map(|(k, v)| (key(k), v)).collect()
}

pub(super) struct Mix {
    fetch: Fetch,
    /// One lock per area, so that two requests do not read the same. eSett's
    /// areas also wait for each other.
    reading: Mutex<BTreeMap<String, Arc<Mutex<()>>>>,
    /// eSett refuses some of several requests at once.
    settling: Mutex<()>,
    store: Store,
}

impl Mix {
    pub(super) fn new(fetch: Fetch, store: Store) -> Self {
        Self {
            fetch,
            reading: Mutex::default(),
            settling: Mutex::default(),
            store,
        }
    }

    async fn read_settled(&self, zone: &str, now: DateTime<Utc>) -> Option<Vec<Month>> {
        let _one_at_a_time = self.settling.lock().await;
        let end = now.format("%Y-%m-%dT00:00:00.000Z").to_string();
        let body = (self.fetch)(url(
            ESETT,
            &[
                // Settlement starts in May 2017.
                ("start", "2017-01-01T00:00:00.000Z"),
                ("end", &end),
                ("mba", zone),
                ("resolution", "month"),
            ],
        ))
        .await?;
        settled(&body, zone, now).filter(|months| !months.is_empty())
    }

    async fn read_country(&self, geo: &str) -> Option<Vec<Month>> {
        let mut query = vec![("format", "JSON"), ("unit", "GWH"), ("geo", geo)];
        query.extend([("siec", "TOTAL"), ("siec", "CF")]);
        query.extend(FUELS.map(|(code, _)| ("siec", code)));
        let body = (self.fetch)(url(EUROSTAT, &query)).await?;
        eurostat(&body, geo)
    }

    async fn mix(
        &self,
        id: String,
        entity: String,
        asked: Option<Level>,
    ) -> Result<Option<Body>, sqlx::Error> {
        let zone = SETTLED.iter().find(|(e, _)| *e == entity).map(|(_, m)| *m);
        let level = asked.unwrap_or(match zone {
            Some(_) => Level::Zone,
            None => Level::Country,
        });
        let geo = country(&entity);
        let (key, provider) = match level {
            Level::Zone => match zone {
                Some(zone) => (zone, "esett"),
                None => return Ok(None),
            },
            Level::Country => (geo, "eurostat"),
        };
        let job = format!("mix/{provider}/{key}");
        let area = match level {
            Level::Zone => Area::Zone(zone_id(&entity).unwrap_or(&entity).to_owned()),
            Level::Country => Area::Country(geo.to_owned()),
        };
        let lock = self
            .reading
            .lock()
            .await
            .entry(job.clone())
            .or_default()
            .clone();
        let _only = lock.lock().await;
        let credit: Option<Credit> =
            allowed_in(PRIVATE_LIVE_POWER_SCOPE, provider, "monthly-production");
        let now = Utc::now();
        let mut read = None;
        let mut months = Vec::new();
        // After the review period earlier values are not shown either.
        if credit.is_some() {
            read = self.store.fetched(&job).await?;
            months = self.months(&area, provider, now).await?;
            if Fetched::due(read, now, TTL, RETRY) {
                let result = match level {
                    Level::Zone => self.read_settled(key, now).await,
                    Level::Country => self.read_country(key).await,
                };
                // An area that has had values does not lose them to an empty answer.
                let result = result.filter(|new| months.is_empty() || !new.is_empty());
                // Waiting for the source can take longer than the retry spacing.
                let now = Utc::now();
                match result {
                    Some(new) => {
                        let answer = Answer {
                            complete: true,
                            ..Answer::new(&job, to_store(new, &area, provider))
                        };
                        self.store.save(answer, now).await;
                    }
                    None => self.store.save_failure(&job, now).await,
                }
                read = self.store.fetched(&job).await?;
                months = self.months(&area, provider, now).await?;
            }
        }
        Ok(Some(Body {
            mode: "private-live-mix",
            generated_at: now,
            zone: id,
            level,
            levels: match zone {
                Some(_) => vec![Level::Zone, Level::Country],
                None => vec![Level::Country],
            },
            country: geo.to_owned(),
            status: Fetched::status(read),
            fetched_at: read.and_then(|r| r.succeeded),
            source: credit
                .filter(|_| !months.is_empty())
                .map(|credit| SourceView { provider, credit }),
            months,
        }))
    }

    async fn months(
        &self,
        area: &Area,
        source: &str,
        now: DateTime<Utc>,
    ) -> Result<Vec<Month>, sqlx::Error> {
        let all = DateTime::UNIX_EPOCH;
        let measure = Measure::MonthlyProduction;
        let mut months: BTreeMap<String, Month> = BTreeMap::new();
        for series in self.store.read(measure, area, all, now).await? {
            if series.source != source {
                continue;
            }
            for v in series.values {
                let name = v
                    .start
                    .with_timezone(&Stockholm)
                    .format("%Y-%m")
                    .to_string();
                let month = months.entry(name.clone()).or_insert_with(|| Month {
                    month: name,
                    estimated: false,
                    gwh: BTreeMap::new(),
                });
                month.estimated |= v.estimated;
                month.gwh.insert(series.variant.clone(), v.value);
            }
        }
        Ok(months.into_values().collect())
    }
}

/// Where the months are from.
#[derive(Serialize)]
#[cfg_attr(test, derive(utoipa::ToSchema))]
#[cfg_attr(test, schema(as = MixSource))]
struct SourceView {
    /// `esett` for a zone, `eurostat` for a country.
    provider: &'static str,
    #[serde(flatten)]
    credit: Credit,
}
/// A zone's or a country's production per month and type.
#[derive(Serialize)]
#[cfg_attr(test, derive(utoipa::ToSchema))]
#[cfg_attr(test, schema(as = Mix))]
pub(super) struct Body {
    #[cfg_attr(test, schema(schema_with = super::api::private_live_mix))]
    mode: &'static str,
    /// When the answer was put together.
    generated_at: DateTime<Utc>,
    /// The zone as named in the request.
    zone: String,
    /// What `months` is about: the one asked for, or the most detailed there
    /// is.
    level: Level,
    /// What can be asked for with this zone.
    levels: Vec<Level>,
    /// Eurostat's code for the zone's country, also when `level` is `zone`.
    /// Greece is `EL` and the United Kingdom `UK`.
    country: String,
    /// How the reads are doing.
    status: Status,
    /// When the source last answered. Null when it never has.
    #[cfg_attr(test, schema(required = true))]
    fetched_at: Option<DateTime<Utc>>,
    /// Whole months only, oldest first. Empty when none has been read.
    months: Vec<Month>,
    /// Who is to be credited. Null when `months` is empty.
    #[cfg_attr(test, schema(required = true))]
    source: Option<SourceView>,
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(utoipa::IntoParams))]
#[cfg_attr(test, into_params(parameter_in = Query))]
struct Selection {
    /// Zone name as in `/api/v1/zones`.
    zone: String,
    /// Zone or whole country. Without it the zone if it has statistics of its
    /// own, otherwise the country.
    level: Option<Level>,
}

/// Get production per month
///
/// Energy per type and calendar month: settlement from eSett for the Swedish,
/// Norwegian and Finnish zones, and official statistics from Eurostat for whole
/// countries. The first answer for an area can take half a minute.
#[cfg_attr(test, utoipa::path(
    get,
    path = "/api/v1/live/mix",
    operation_id = "getMix",
    params(Selection),
    responses(
        (status = 200, description = "Successful response", body = Body, content_type = "application/json", headers(("Cache-Control" = String, description = "no-store"))),
        crate::error::responses::Denied,
        crate::error::responses::Invalid,
        crate::error::responses::Missing,
        crate::error::responses::Internal,
        crate::error::responses::Database,
    )
))]
async fn mix(
    _: Local,
    State(service): State<Arc<Mix>>,
    Query(selection): Query<Selection>,
) -> Result<Response, ApiError> {
    let id = selection.zone;
    // On the map and in Eurostat, but not in the Grid API.
    let isolated = ["IS", "MT"].contains(&id.as_str()).then(|| id.clone());
    let Some(entity) = grid_entity(&id).or(isolated) else {
        return Err(ApiError::ZONE);
    };
    // A task of its own: a disconnecting client must not cancel the read.
    let read = tokio::spawn(async move { service.mix(id, entity, selection.level).await });
    let body = read.await??.ok_or(ApiError::LEVEL)?;
    Ok(uncached(body))
}

pub(super) fn router(service: Mix) -> Router {
    Router::new()
        .route("/api/v1/live/mix", get(mix))
        .with_state(Arc::new(service))
}

#[cfg(test)]
pub(super) fn openapi() -> utoipa::openapi::OpenApi {
    #[derive(utoipa::OpenApi)]
    #[openapi(paths(mix))]
    struct Api;
    <Api as utoipa::OpenApi>::openapi()
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::{StatusCode, header};
    use axum::{body::Body as Bytes, http::Request};
    use chrono::TimeZone;
    use serde_json::{Value as Json_, json};
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use tower::ServiceExt;

    async fn memory() -> Store {
        Store::in_memory().await.unwrap()
    }

    /// Invented values only.
    fn settlement(zone: &str) -> Vec<u8> {
        let row = |month: &str| {
            json!({"timestamp":format!("{month}-01T00:00:00"),"mba":market_name(zone).unwrap(),"hydro":1000.0,
            "nuclear":2000.0,"solar":0,"thermal":null,"wind":300.0,"windOffshore":200.0,
            "energyStorage":0,"other":0,"total":3500.0})
        };
        serde_json::to_vec(&json!([row("2026-10"), row("2026-11"), row("2026-12")])).unwrap()
    }

    /// Two months; the first has only the sum of what was burned.
    fn statistics(geo: &str) -> Vec<u8> {
        serde_json::to_vec(&json!({
            "id":["freq","siec","unit","geo","time"],"size":[1,5,1,1,2],
            "dimension":{
                "freq":{"category":{"index":{"M":0}}},"unit":{"category":{"index":{"GWH":0}}},
                "geo":{"category":{"index":{geo:0}}},
                "siec":{"category":{"index":{"TOTAL":0,"CF":1,"G3000":2,"RA300":3,"RA400":4}}},
                "time":{"category":{"index":{"2016-12":0,"2017-01":1}}}},
            "value":{"0":1000.0,"1":1000.0,"2":600.0,"3":600.0,"5":600.0,"6":400.0,"7":300.0,"8":0.0,"9":0.0},
            "status":{"7":"p"}
        }))
        .unwrap()
    }

    fn fake(calls: Arc<AtomicUsize>, down: Arc<AtomicBool>) -> Fetch {
        Arc::new(move |url: reqwest::Url| {
            calls.fetch_add(1, Ordering::SeqCst);
            let asked = |name: &str| {
                let found = url.query_pairs().find(|(k, _)| k == name);
                found.unwrap().1.into_owned()
            };
            let body = match url.host_str().unwrap() {
                "api.opendata.esett.com" => settlement(&asked("mba")),
                _ => statistics(&asked("geo")),
            };
            let body = (!down.load(Ordering::SeqCst)).then_some(body);
            Box::pin(async move { body })
        })
    }

    async fn request(app: &Router, path: &str, host: &str) -> (StatusCode, Json_) {
        let request = Request::get(path)
            .header(header::HOST, host)
            .body(Bytes::empty())
            .unwrap();
        let response = app.clone().oneshot(request).await.unwrap();
        let status = response.status();
        let bytes = axum::body::to_bytes(response.into_body(), 1 << 21)
            .await
            .unwrap();
        (status, serde_json::from_slice(&bytes).unwrap_or_default())
    }

    #[test]
    fn a_month_is_left_out_until_it_is_settled() {
        let zone = "10Y1001A1001A46L";
        let at = |day| Utc.with_ymd_and_hms(2026, 12, day, 12, 0, 0).unwrap();
        let months = |now| settled(&settlement(zone), zone, now).unwrap();
        assert_eq!(months(at(14)).len(), 1);
        let read = months(at(15));
        assert_eq!(read.last().unwrap().month, "2026-11");
        // Wind on land and at sea are one type; unreported and unused are none.
        let kinds: Vec<_> = read[0].gwh.iter().map(|(k, v)| (k.as_str(), *v)).collect();
        assert_eq!(kinds, [("hydro", 1.0), ("nuclear", 2.0), ("wind", 0.5)]);
        assert!(settled(&settlement("10Y1001A1001A47J"), zone, at(15)).is_none());
    }

    #[test]
    fn what_the_types_leave_unexplained_is_shown() {
        let months = eurostat(&statistics("DE"), "DE").unwrap();
        // Everything burned, before fuels were split.
        assert_eq!(months[0].gwh["thermal"], 600.0);
        assert_eq!(months[0].gwh["wind"], 400.0);
        assert!(!months[0].estimated && !months[0].gwh.contains_key("unspecified"));
        assert_eq!(months[1].gwh["gas"], 600.0);
        assert_eq!(months[1].gwh["unspecified"], 100.0);
        assert!(!months[1].gwh.contains_key("thermal"));
        assert!(eurostat(&statistics("DE"), "FR").is_none());
    }

    #[test]
    fn a_zero_fuel_beside_an_unsplit_sum_is_unknown() {
        let mut set: Json_ = serde_json::from_slice(&statistics("IT")).unwrap();
        set["value"]["4"] = 0.0.into();
        set["status"]["2"] = "e".into();
        let months = eurostat(&serde_json::to_vec(&set).unwrap(), "IT").unwrap();
        assert!(!months[0].gwh.contains_key("gas"));
        assert_eq!(months[0].gwh["thermal"], 600.0);
        assert!(months[0].estimated);
        assert_eq!(months[1].gwh["gas"], 600.0);
    }

    #[tokio::test]
    async fn an_empty_answer_does_not_replace_history() {
        let empty = Arc::new(AtomicBool::new(false));
        let (full, switch) = (fake(Arc::default(), Arc::default()), empty.clone());
        let fetch: Fetch = Arc::new(move |url| {
            let answer = full(url);
            let empty = switch.load(Ordering::SeqCst);
            Box::pin(async move {
                let mut set: Json_ = serde_json::from_slice(&answer.await?).ok()?;
                if empty {
                    set["value"] = json!({});
                }
                serde_json::to_vec(&set).ok()
            })
        });
        let service = Mix::new(fetch, memory().await);
        let read = || service.mix("FR".into(), "FR".into(), None);
        let before = read().await.unwrap().unwrap().months;
        empty.store(true, Ordering::SeqCst);
        service.store.age(Duration::days(2)).await;
        let after = read().await.unwrap().unwrap();
        assert_eq!((after.status, after.months), (Status::Stale, before));
    }

    #[test]
    fn eurostat_codes_of_zones() {
        for (entity, code) in [
            ("SE-SE3", "SE"),
            ("DE-LU", "DE"),
            ("GR", "EL"),
            ("GB", "UK"),
            ("SEM", "IE"),
            ("FI", "FI"),
        ] {
            assert_eq!(country(entity), code);
        }
    }

    #[tokio::test]
    async fn zones_and_countries_are_kept_apart_and_reused() {
        let calls = Arc::new(AtomicUsize::new(0));
        let app = router(Mix::new(
            fake(calls.clone(), Arc::default()),
            memory().await,
        ));
        let (_, zone) = request(&app, "/api/v1/live/mix?zone=SE3", "localhost").await;
        assert_eq!(zone["level"], "zone");
        assert_eq!(zone["source"]["provider"], "esett");
        let country = "/api/v1/live/mix?zone=SE3&level=country";
        let (_, body) = request(&app, country, "localhost").await;
        assert_eq!(body["country"], "SE");
        assert_eq!(body["source"]["provider"], "eurostat");
        // Zones in one country share its statistics.
        request(&app, "/api/v1/live/mix?zone=SE4&level=country", "localhost").await;
        assert_eq!(calls.load(Ordering::SeqCst), 2);
        let (_, body) = request(&app, "/api/v1/live/mix?zone=IT_SUD", "localhost").await;
        assert_eq!(body["level"], "country");
        assert_eq!(body["levels"], json!(["country"]));
        let (_, body) = request(&app, "/api/v1/live/mix?zone=MT", "localhost").await;
        assert_eq!(body["country"], "MT");
    }

    #[tokio::test]
    async fn stored_months_survive_a_restart_and_a_failed_read() {
        let store = memory().await;
        let (calls, down) = (
            Arc::new(AtomicUsize::new(0)),
            Arc::new(AtomicBool::new(false)),
        );
        let fetch = fake(calls.clone(), down.clone());
        let first = router(Mix::new(fetch.clone(), store.clone()));
        let (_, before) = request(&first, "/api/v1/live/mix?zone=FI", "localhost").await;
        down.store(true, Ordering::SeqCst);
        store.age(Duration::days(2)).await;
        let again = Mix::new(fetch, store);
        let again = router(again);
        let (_, after) = request(&again, "/api/v1/live/mix?zone=FI", "localhost").await;
        assert_eq!(after["status"], "stale");
        assert_eq!(before["months"], after["months"]);
        // The failure is not repeated at once.
        request(&again, "/api/v1/live/mix?zone=FI", "localhost").await;
        assert_eq!(calls.load(Ordering::SeqCst), 2);
    }

    #[tokio::test]
    async fn refused_requests_contact_nothing() {
        let calls = Arc::new(AtomicUsize::new(0));
        let app = router(Mix::new(
            fake(calls.clone(), Arc::default()),
            memory().await,
        ));
        for (query, host, expected) in [
            ("?zone=SE3", "attacker.example", StatusCode::FORBIDDEN),
            ("", "localhost", StatusCode::BAD_REQUEST),
            ("?zone=../x", "localhost", StatusCode::NOT_FOUND),
            // eSett has no types for Danish zones.
            ("?zone=DK_1&level=zone", "localhost", StatusCode::NOT_FOUND),
        ] {
            let path = format!("/api/v1/live/mix{query}");
            assert_eq!(request(&app, &path, host).await.0, expected, "{path}");
        }
        assert_eq!(calls.load(Ordering::SeqCst), 0);
    }
}
