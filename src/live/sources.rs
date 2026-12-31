//! Sources that only Sweden's zones and connections have. One read of these
//! often gives several series.
use super::catalog::{border, zone_id};
use super::mix::month;
use super::net::{ELPRISET, Fetch, allowed_in, iso, midnight, url};
use super::parse::{self, BORDERS, Flows};
use crate::rights::PRIVATE_LIVE_SCOPE;
use crate::store::{Area, Key, Measure, Value};
use chrono::{DateTime, Duration, NaiveDate, NaiveTime, Utc};
use chrono_tz::Europe::Stockholm;
use std::collections::BTreeMap;

pub(super) const ZONES: [&str; 4] = ["SE1", "SE2", "SE3", "SE4"];
/// Market balance area codes of the same zones.
const ZONE_EIC: [&str; 4] = [
    "10Y1001A1001A44P",
    "10Y1001A1001A45N",
    "10Y1001A1001A46L",
    "10Y1001A1001A47J",
];
const SVK_RESOURCE: &str = "4aa94b88-9f42-4f0a-a6a8-8e47aadc782a";
/// Swedish time before which tomorrow's prices are not asked for at
/// elprisetjustnu.se, which would be in vain every five minutes.
const PUBLISHED: NaiveTime = NaiveTime::from_hms_opt(12, 45, 0).expect("a time of day");
/// Settled days shown, and reached on the first read.
pub(super) const SETTLED_DAYS: i64 = 90;
/// The same month last year too.
pub(super) const MONTHS: usize = 13;
/// The ends of a connection that JAO publishes apart from its zones: part of
/// SE3–SE4, and not on the map.
pub(super) const SOUTHWEST: (&str, &str) = ("SE3SWL", "SE4");

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Source {
    /// Fills in the prices that ENTSO-E lacks.
    Elpriset,
    Svk,
    Fingrid,
    Energinet,
    Jao,
    Esett,
    Scb,
}

impl Source {
    /// Its name in the database and in the rights registry.
    pub fn id(self) -> &'static str {
        match self {
            Source::Elpriset => "elprisetjustnu",
            Source::Svk => "svk",
            Source::Fingrid => "fingrid",
            Source::Energinet => "energinet",
            Source::Jao => "jao",
            Source::Esett => "esett",
            Source::Scb => "scb",
        }
    }
    pub fn refresh(self) -> Duration {
        match self {
            Source::Esett => Duration::hours(1),
            Source::Scb => Duration::days(1),
            _ => Duration::minutes(5),
        }
    }
    /// Hours that are read again each time, since values come late or change.
    pub fn again(self) -> i64 {
        match self {
            Source::Svk => 1,
            Source::Fingrid => 12,
            Source::Energinet => 6,
            Source::Esett => 10 * 24,
            // Their reads always span the same time.
            Source::Elpriset | Source::Jao | Source::Scb => 0,
        }
    }
    /// Whether an answer holds everything since the time asked from.
    pub fn whole(self) -> bool {
        !matches!(self, Source::Elpriset | Source::Jao | Source::Scb)
    }
    /// The connections whose flow it measures.
    pub fn borders(self) -> &'static [(&'static str, &'static str)] {
        match self {
            Source::Svk => &BORDERS,
            Source::Fingrid => &[("SE1", "FI"), ("SE3", "FI")],
            Source::Energinet => &[("SE3", "DK1"), ("SE4", "DK2")],
            _ => &[],
        }
    }

    /// Reads `back` from now, for one zone where the source is asked by zone.
    pub async fn read(
        self,
        fetch: &Fetch,
        area: &Area,
        back: Duration,
        now: DateTime<Utc>,
    ) -> Option<Vec<(Key, Vec<Value>)>> {
        match self {
            // Asked for by day, once it is known which days are missing.
            Source::Elpriset => None,
            Source::Svk => measured(self, 15, svk(fetch, back).await?),
            Source::Fingrid => measured(self, 15, fingrid(fetch, now - back, now).await?),
            Source::Energinet => measured(self, 5, energinet(fetch, now - back).await?),
            Source::Jao => capacity(fetch, now).await,
            Source::Esett => settled(fetch, area, now - back, now).await,
            Source::Scb => monthly(fetch).await,
        }
    }

    fn key(self, measure: Measure, area: Area, unit: &'static str) -> Key {
        Key {
            measure,
            area,
            variant: String::new(),
            source: self.id(),
            unit,
        }
    }

    /// The grant for its series, without which it is not contacted.
    fn granted(self, series: &str) -> Option<()> {
        allowed_in(PRIVATE_LIVE_SCOPE, self.id(), series).map(|_| ())
    }
}

/// The market name of a Swedish zone, as these sources have it.
fn market_name(area: &Area) -> Option<&'static str> {
    let Area::Zone(id) = area else { return None };
    ZONES.into_iter().find(|z| zone_id(z) == Some(id))
}

/// The days from yesterday to tomorrow that `known` does not wholly cover.
pub(super) fn missing_days(known: &[Value], now: DateTime<Utc>) -> Vec<NaiveDate> {
    let local = now.with_timezone(&Stockholm);
    let today = local.date_naive();
    // Tomorrow is published around 13:00; its absence is normal.
    let last = i64::from(local.time() >= PUBLISHED);
    (-1..=last)
        .map(|days| today + Duration::days(days))
        .filter(|&date| {
            let mut covered = midnight(date);
            for v in known {
                if v.start > covered {
                    break;
                }
                covered = covered.max(v.end);
            }
            covered < midnight(date + Duration::days(1))
        })
        .collect()
}

/// Prices of the days asked for.
pub(super) async fn elpriset(
    fetch: &Fetch,
    area: &Area,
    days: &[NaiveDate],
    now: DateTime<Utc>,
) -> Option<Vec<(Key, Vec<Value>)>> {
    Source::Elpriset.granted("day-ahead-price")?;
    let zone = market_name(area)?;
    let mut points = Vec::new();
    for date in days {
        let path = format!(
            "https://{ELPRISET}/api/v1/prices/{}_{zone}.json",
            date.format("%Y/%m-%d")
        );
        if let Some(body) = fetch(url(&path, &[])).await
            && let Ok(day) = parse::elpriset(&body)
        {
            points.extend(day);
        }
    }
    let today = now.with_timezone(&Stockholm).date_naive();
    // Tomorrow alone may simply not be out yet.
    let expected = days.iter().any(|&date| date <= today);
    let key = Source::Elpriset.key(Measure::DayAheadPrice, area.clone(), "EUR/MWh");
    (!points.is_empty() || !expected).then(|| vec![(key, points)])
}

fn measured(source: Source, minutes: i64, flows: Flows) -> Option<Vec<(Key, Vec<Value>)>> {
    let step = Duration::minutes(minutes);
    let of = |((a, b), points): (_, BTreeMap<DateTime<Utc>, f64>)| {
        let (area, sign) = border(a, b).expect("Swedish borders are on the map");
        let points = points.into_iter();
        (
            source.key(Measure::PhysicalFlow, area, "MW"),
            points
                .map(|(at, mw)| Value::new(at, at + step, sign * mw))
                .collect(),
        )
    };
    (!flows.is_empty()).then(|| flows.into_iter().map(of).collect())
}

async fn svk(fetch: &Fetch, back: Duration) -> Option<Flows> {
    Source::Svk.granted("physical-flow")?;
    // Newest first, about 1300 a day, so the fewer reach 18 hours back.
    let limit = if back > Duration::hours(16) {
        "10000"
    } else {
        "1000"
    };
    let body = fetch(url(
        "https://data.svk.se/api/3/action/datastore_search",
        &[
            ("resource_id", SVK_RESOURCE),
            ("limit", limit),
            ("sort", "start_time_utc desc"),
        ],
    ))
    .await?;
    parse::svk(&body).ok()
}

/// Measured flows on the Finnish borders, much fresher than the Svk page.
/// One request per refresh stays far inside Fingrid's per-key limits.
async fn fingrid(fetch: &Fetch, from: DateTime<Utc>, to: DateTime<Utc>) -> Option<Flows> {
    Source::Fingrid.granted("physical-flow")?;
    let body = fetch(url(
        "https://data.fingrid.fi/api/data",
        &[
            ("datasets", "60,61"),
            ("startTime", &iso(from)),
            ("endTime", &iso(to)),
            ("format", "json"),
            ("pageSize", "2000"),
        ],
    ))
    .await?;
    parse::fingrid(&body).ok()
}

/// Fresher preliminary flows on the Danish borders.
async fn energinet(fetch: &Fetch, from: DateTime<Utc>) -> Option<Flows> {
    Source::Energinet.granted("physical-flow")?;
    let start = from.format("%Y-%m-%dT%H:%M").to_string();
    let body = fetch(url(
        "https://api.energidataservice.dk/dataset/ElectricityProdex5MinRealtime",
        &[
            ("start", &start),
            ("timezone", "UTC"),
            ("columns", "Minutes5UTC,PriceArea,ExchangeSweden"),
            ("sort", "Minutes5UTC desc"),
            ("limit", "5000"),
        ],
    ))
    .await?;
    parse::energinet(&body).ok()
}

/// Maximum exchange on every connection that JAO's Nordic page has.
async fn capacity(fetch: &Fetch, now: DateTime<Utc>) -> Option<Vec<(Key, Vec<Value>)>> {
    Source::Jao.granted("nordic-max-exchange")?;
    // The publication tool accepts at most two days. Reach back far enough
    // to match the delayed flow observations.
    let from = now - Duration::hours(12);
    let body = fetch(url(
        "https://publicationtool.jao.eu/nordic/api/data/maxExchanges",
        &[
            ("FromUtc", &iso(from)),
            ("ToUtc", &iso(from + Duration::days(2))),
        ],
    ))
    .await?;
    let mut borders: BTreeMap<Area, Vec<Value>> = BTreeMap::new();
    for (at, columns) in parse::jao(&body).ok()? {
        for (pair, mw) in columns {
            let ends = pair.split_once('_');
            let ids = ends.and_then(|(a, b)| zone_id(a).zip(zone_id(b)));
            if let Some((a, b)) = ids {
                let point = Value::new(at, at + Duration::minutes(15), mw);
                let border = Area::Border(a.to_owned(), b.to_owned());
                borders.entry(border).or_default().push(point);
            }
        }
    }
    let of = |(area, points)| {
        let key = Key {
            variant: "nordic".to_owned(),
            ..Source::Jao.key(Measure::TransferCapacity, area, "MW")
        };
        (key, points)
    };
    (!borders.is_empty()).then(|| borders.into_iter().map(of).collect())
}

/// Daily settled consumption. Settlement trails delivery by some days.
async fn settled(
    fetch: &Fetch,
    area: &Area,
    from: DateTime<Utc>,
    now: DateTime<Utc>,
) -> Option<Vec<(Key, Vec<Value>)>> {
    Source::Esett.granted("settlement-consumption")?;
    let zone = market_name(area)?;
    let code = ZONES.iter().position(|z| *z == zone).map(|i| ZONE_EIC[i])?;
    let day = |at: DateTime<Utc>| midnight(at.with_timezone(&Stockholm).date_naive());
    let stamp = |at: DateTime<Utc>| at.format("%Y-%m-%dT%H:%M:%S.000Z").to_string();
    let body = fetch(url(
        "https://api.opendata.esett.com/EXP15/Consumption",
        &[
            ("start", &stamp(day(from))),
            ("end", &stamp(day(now))),
            ("mba", code),
        ],
    ))
    .await?;
    let days = parse::esett(&body, zone).ok()?.into_iter();
    let points: Vec<Value> = days
        .map(|d| {
            let end = midnight(d.date + Duration::days(1));
            Value::new(midnight(d.date), end, d.gwh)
        })
        .collect();
    let key = Source::Esett.key(Measure::DailyConsumption, area.clone(), "GWh");
    (!points.is_empty()).then(|| vec![(key, points)])
}

async fn monthly(fetch: &Fetch) -> Option<Vec<(Key, Vec<Value>)>> {
    Source::Scb.granted("monthly-use")?;
    let body = fetch(url(
        "https://statistikdatabasen.scb.se/api/v2/tables/TAB78/data",
        &[
            ("lang", "sv"),
            ("outputFormat", "json-stat2"),
            ("valueCodes[ProdAnv]", "Användning"),
            ("valueCodes[Elomrade]", "*"),
            ("valueCodes[ContentsCode]", "00000023"),
            ("valueCodes[Tid]", &format!("top({MONTHS})")),
        ],
    ))
    .await?;
    let monthly = parse::scb(&body).ok()?;
    let of = |(name, gwh): (&&str, &Vec<Option<f64>>)| {
        let points = monthly.months.iter().zip(gwh).filter_map(|(label, gwh)| {
            let first = format!("{}-01", label.replace('M', "-"));
            let (start, end) = month(first.parse().ok()?)?;
            Some(Value::new(start, end, (*gwh)?))
        });
        let area = Area::Zone(zone_id(name).expect("Swedish zones are on the map").into());
        let key = Source::Scb.key(Measure::MonthlyConsumption, area, "GWh");
        (key, points.collect())
    };
    Some(ZONES.iter().zip(&monthly.gwh).map(of).collect())
}

/// Invented answers from every source here, around the current time.
#[cfg(test)]
pub(super) fn fake(url: &reqwest::Url) -> Option<Vec<u8>> {
    use serde_json::json;
    let get = |key: &str| {
        let found = url.query_pairs().find(|(k, _)| k == key);
        found.map(|(_, v)| v.into_owned())
    };
    let now = Utc::now();
    let quarters = |from: DateTime<Utc>, until: DateTime<Utc>| {
        let starts = std::iter::successors(Some(from), |at| Some(*at + Duration::minutes(15)));
        starts.take_while(move |at| *at < until)
    };
    let hour = now - Duration::seconds(now.timestamp() % 3600);
    let plain = |at: DateTime<Utc>| at.format("%Y-%m-%dT%H:%M:%S").to_string();
    let body = match url.host_str()? {
        // Behind the others, as it is.
        "data.svk.se" => {
            let rows = BORDERS.map(|(a, b)| {
                json!({"from_bidding_zone": a, "to_bidding_zone": b, "power_unit": "MW",
                    "start_time_utc": plain(hour - Duration::hours(2)), "power": 100})
            });
            json!({"success": true, "result": {"records": rows}})
        }
        "data.fingrid.fi" => {
            let at = iso(hour - Duration::minutes(30));
            json!({"data": [{"datasetId": 60, "startTime": at, "value": -30},
                {"datasetId": 61, "startTime": at, "value": -40}]})
        }
        "api.energidataservice.dk" => {
            let at = plain(now - Duration::minutes(10));
            let row = |area| json!({"Minutes5UTC": at, "PriceArea": area, "ExchangeSweden": 7});
            json!({"dataset": "ElectricityProdex5MinRealtime", "records": [row("DK1"), row("DK2")]})
        }
        "publicationtool.jao.eu" => {
            let borders = BORDERS.into_iter().chain([SOUTHWEST]);
            let mut row = serde_json::Map::new();
            for (a, b) in borders {
                row.insert(format!("border_{a}_{b}"), json!(1000));
                row.insert(format!("border_{b}_{a}"), json!(2000));
            }
            let from = hour - Duration::hours(12);
            let rows = quarters(from, from + Duration::hours(24)).map(|at| {
                row.insert("dateTimeUtc".into(), json!(iso(at)));
                json!(row)
            });
            json!({"data": rows.collect::<Vec<_>>()})
        }
        ELPRISET => {
            let day = url.path().strip_prefix("/api/v1/prices/")?.get(..10)?;
            let day: NaiveDate = day.replace('/', "-").parse().ok()?;
            let rows = quarters(midnight(day), midnight(day + Duration::days(1))).map(|at| {
                json!({"EUR_per_kWh": 0.042, "time_start": iso(at),
                    "time_end": iso(at + Duration::minutes(15))})
            });
            json!(rows.collect::<Vec<_>>())
        }
        "api.opendata.esett.com" => {
            let i = ZONE_EIC
                .iter()
                .position(|eic| get("mba").as_deref() == Some(eic))?;
            let (from, to) = (get("start")?.parse().ok()?, get("end")?.parse().ok()?);
            let rows = quarters(from, to)
                .map(|at| json!({"timestampUTC": iso(at), "mba": ZONES[i], "total": -10}));
            json!(rows.collect::<Vec<_>>())
        }
        "statistikdatabasen.scb.se" => {
            let index = |keys: &[&str]| {
                let of = |(i, key): (usize, &&str)| ((*key).to_owned(), json!(i));
                let index: serde_json::Map<_, _> = keys.iter().enumerate().map(of).collect();
                json!({"category": {"index": index}})
            };
            let months: Vec<String> = (0..2)
                .map(|back| {
                    (now - Duration::days(100 - 31 * back))
                        .format("%YM%m")
                        .to_string()
                })
                .collect();
            let months: Vec<&str> = months.iter().map(String::as_str).collect();
            json!({"id": ["ProdAnv", "Elomrade", "ContentsCode", "Tid"], "size": [1, 4, 1, 2],
                "value": [1, 2, 3, 4, 5, 6, 7, 8],
                "dimension": {"ProdAnv": index(&["Användning"]), "Elomrade": index(&ZONES),
                    "ContentsCode": index(&["x"]), "Tid": index(&months)}})
        }
        _ => return None,
    };
    Some(serde_json::to_vec(&body).expect("plain JSON"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn tomorrow_can_be_missing_but_not_today() {
        let nothing = super::super::net::no_fetch();
        let now = Utc::now();
        let today = now.with_timezone(&Stockholm).date_naive();
        let area = Area::Zone("SE_1".into());
        let read = async |days: &[NaiveDate]| elpriset(&nothing, &area, days, now).await;
        let tomorrow = today + Duration::days(1);
        assert!(read(&[tomorrow]).await.is_some());
        assert!(read(&[today, tomorrow]).await.is_none());
    }

    #[test]
    fn a_day_counts_as_missing_until_all_of_it_is_known() {
        let time = |t: &str| t.parse::<DateTime<Utc>>().unwrap();
        let date = |t: &str| t.parse::<NaiveDate>().unwrap();
        // Yesterday from 23:00 UTC on, and today but for its last hour.
        let first = Value::new(
            time("2026-01-13T23:00:00Z"),
            time("2026-01-14T23:00:00Z"),
            1.0,
        );
        let second = Value::new(first.end, time("2026-01-15T22:00:00Z"), 1.0);
        let known = [first, second];
        let morning = time("2026-01-15T08:00:00Z");
        assert_eq!(missing_days(&known, morning), [date("2026-01-15")]);
        let afternoon = time("2026-01-15T12:00:00Z");
        let missing = [date("2026-01-15"), date("2026-01-16")];
        assert_eq!(missing_days(&known, afternoon), missing);
        assert_eq!(missing_days(&[], morning).len(), 2);
    }
}
