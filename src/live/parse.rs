//! Strict, pure parsing of the upstream pages the private view reads.
use chrono::{DateTime, Duration, NaiveDate, NaiveDateTime, NaiveTime, TimeZone, Utc};
use chrono_tz::Europe::Stockholm;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

/// Upstream bodies and values are never put into errors.
#[derive(Debug, PartialEq, Eq)]
pub struct Invalid;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Point {
    pub start: DateTime<Utc>,
    pub end: DateTime<Utc>,
    pub value: f64,
}

/// Borders touching SE1–SE4. Flow is signed positive `a` → `b`.
pub const BORDERS: [(&str, &str); 14] = [
    ("SE1", "SE2"),
    ("SE2", "SE3"),
    ("SE3", "SE4"),
    ("SE1", "FI"),
    ("SE3", "FI"),
    ("SE1", "NO4"),
    ("SE2", "NO3"),
    ("SE2", "NO4"),
    ("SE3", "NO1"),
    ("SE3", "DK1"),
    ("SE4", "DK2"),
    ("SE4", "DE"),
    ("SE4", "LT"),
    ("SE4", "PL"),
];

fn finite(v: f64) -> Result<f64, Invalid> {
    (v.is_finite() && v.abs() < 1e7).then_some(v).ok_or(Invalid)
}

/// The length of each interval, from the distance to its nearest neighbour:
/// a Grid API series labelled as quarters can hold hours. `label` is used
/// where no neighbour is close enough to tell.
pub(super) fn steps(starts: &[DateTime<Utc>], label: Duration) -> Vec<Duration> {
    let length = |gap: Duration| [15, 30, 60].contains(&gap.num_minutes()).then_some(gap);
    (0..starts.len())
        .map(|i| {
            let before = i.checked_sub(1).and_then(|p| length(starts[i] - starts[p]));
            let after = starts.get(i + 1).and_then(|&next| length(next - starts[i]));
            before.into_iter().chain(after).min().unwrap_or(label)
        })
        .collect()
}

/// A Rebase Grid API values page for one 15-minute series. Null values are gaps.
pub fn grid(bytes: &[u8], entity: &str, name: &str, unit: &str) -> Result<Vec<Point>, Invalid> {
    #[derive(Deserialize)]
    struct Page {
        entity: String,
        name: String,
        provider: String,
        unit: String,
        resolution: String,
        points: Vec<Row>,
    }
    #[derive(Deserialize)]
    struct Row {
        valid_time: DateTime<Utc>,
        value: Option<f64>,
    }
    let page: Page = serde_json::from_slice(bytes).map_err(|_| Invalid)?;
    let step = match page.resolution.as_str() {
        "PT15M" => Duration::minutes(15),
        "PT60M" | "PT1H" => Duration::hours(1),
        _ => return Err(Invalid),
    };
    if page.entity != entity || page.name != name || page.provider != "entsoe" || page.unit != unit
    {
        return Err(Invalid);
    }
    let mut points = BTreeMap::new();
    for row in page.points {
        if let Some(value) = row.value {
            let point = Point {
                start: row.valid_time,
                end: row.valid_time + step,
                value: finite(value)?,
            };
            if points.insert(row.valid_time, point).is_some() {
                return Err(Invalid);
            }
        }
    }
    let starts: Vec<_> = points.keys().copied().collect();
    Ok(points
        .into_values()
        .zip(steps(&starts, step))
        .map(|(point, step)| Point {
            end: point.start + step,
            ..point
        })
        .collect())
}

/// One day of elprisetjustnu.se prices, converted to EUR/MWh.
pub fn elpriset(bytes: &[u8]) -> Result<Vec<Point>, Invalid> {
    #[derive(Deserialize)]
    struct Row {
        #[serde(rename = "EUR_per_kWh")]
        eur_per_kwh: f64,
        time_start: DateTime<Utc>,
        time_end: DateTime<Utc>,
    }
    let rows: Vec<Row> = serde_json::from_slice(bytes).map_err(|_| Invalid)?;
    rows.into_iter()
        .map(|r| {
            if r.time_end <= r.time_start {
                return Err(Invalid);
            }
            Ok(Point {
                start: r.time_start,
                end: r.time_end,
                value: finite(r.eur_per_kwh * 1000.0)?,
            })
        })
        .collect()
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Flow {
    pub at: DateTime<Utc>,
    /// Signed MW, positive `a` → `b`.
    pub mw: f64,
}

/// Latest reported quarter per border from Svenska kraftnät's datastore page.
/// An unreported border stays absent; it is not zero.
pub fn svk(bytes: &[u8]) -> Result<BTreeMap<(&'static str, &'static str), Flow>, Invalid> {
    #[derive(Deserialize)]
    struct Envelope {
        success: bool,
        result: Page,
    }
    #[derive(Deserialize)]
    struct Page {
        records: Vec<Row>,
    }
    #[derive(Deserialize)]
    struct Row {
        from_bidding_zone: String,
        to_bidding_zone: String,
        start_time_utc: String,
        power_unit: String,
        power: Option<f64>,
    }
    let envelope: Envelope = serde_json::from_slice(bytes).map_err(|_| Invalid)?;
    if !envelope.success {
        return Err(Invalid);
    }
    let zone = |z: &str| {
        if z == "DELU" {
            "DE".into()
        } else {
            z.to_owned()
        }
    };
    let mut latest: BTreeMap<(&str, &str), Flow> = BTreeMap::new();
    for row in envelope.result.records {
        let (from, to) = (zone(&row.from_bidding_zone), zone(&row.to_bidding_zone));
        let Some(&border) = BORDERS
            .iter()
            .find(|(a, b)| (*a == from && *b == to) || (*a == to && *b == from))
        else {
            continue;
        };
        let Some(power) = row.power else { continue };
        if row.power_unit != "MW" || power < 0.0 {
            return Err(Invalid);
        }
        let at = NaiveDateTime::parse_from_str(&row.start_time_utc, "%Y-%m-%dT%H:%M:%S")
            .map_err(|_| Invalid)?
            .and_utc();
        let mw = finite(if border.0 == from { power } else { -power })?;
        if latest.get(&border).is_none_or(|old| old.at < at) {
            latest.insert(border, Flow { at, mw });
        }
    }
    Ok(latest)
}

/// Fingrid's measured 15-minute transmission series: dataset 60 is FI–SE1 and
/// 61 is FI–SE3. Fingrid signs positive from Finland, the reverse of
/// [`BORDERS`], so the sign is flipped. Latest value per border.
pub fn fingrid(bytes: &[u8]) -> Result<BTreeMap<(&'static str, &'static str), Flow>, Invalid> {
    #[derive(Deserialize)]
    struct Page {
        data: Vec<Row>,
    }
    #[derive(Deserialize)]
    struct Row {
        #[serde(rename = "datasetId")]
        dataset: u32,
        #[serde(rename = "startTime")]
        start: DateTime<Utc>,
        value: Option<f64>,
    }
    let page: Page = serde_json::from_slice(bytes).map_err(|_| Invalid)?;
    let mut latest: BTreeMap<(&str, &str), Flow> = BTreeMap::new();
    for row in page.data {
        let border = match row.dataset {
            60 => ("SE1", "FI"),
            61 => ("SE3", "FI"),
            _ => return Err(Invalid),
        };
        let Some(value) = row.value else { continue };
        let flow = Flow {
            at: row.start,
            mw: finite(-value)?,
        };
        if latest.get(&border).is_none_or(|old| old.at < flow.at) {
            latest.insert(border, flow);
        }
    }
    Ok(latest)
}

/// Energinet's five-minute exchange with Sweden. Positive is import to Denmark,
/// which is Sweden → Denmark and so matches [`BORDERS`]. DK2 already includes
/// Bornholm. Preliminary measurements, latest per border.
pub fn energinet(bytes: &[u8]) -> Result<BTreeMap<(&'static str, &'static str), Flow>, Invalid> {
    #[derive(Deserialize)]
    struct Page {
        dataset: String,
        records: Vec<Row>,
    }
    #[derive(Deserialize)]
    struct Row {
        #[serde(rename = "Minutes5UTC")]
        utc: String,
        #[serde(rename = "PriceArea")]
        area: String,
        #[serde(rename = "ExchangeSweden")]
        exchange: Option<f64>,
    }
    let page: Page = serde_json::from_slice(bytes).map_err(|_| Invalid)?;
    if page.dataset != "ElectricityProdex5MinRealtime" {
        return Err(Invalid);
    }
    let mut latest: BTreeMap<(&str, &str), Flow> = BTreeMap::new();
    for row in page.records {
        let border = match row.area.as_str() {
            "DK1" => ("SE3", "DK1"),
            "DK2" => ("SE4", "DK2"),
            _ => return Err(Invalid),
        };
        let Some(value) = row.exchange else { continue };
        let at = NaiveDateTime::parse_from_str(&row.utc, "%Y-%m-%dT%H:%M:%S")
            .map_err(|_| Invalid)?
            .and_utc();
        let flow = Flow {
            at,
            mw: finite(value)?,
        };
        if latest.get(&border).is_none_or(|old| old.at < at) {
            latest.insert(border, flow);
        }
    }
    Ok(latest)
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Day {
    pub date: NaiveDate,
    pub gwh: f64,
}

/// eSett settlement consumption for one zone: MWh per quarter, negative for
/// consumption. Only complete, settled Swedish market days are summed. A quarter
/// that is not yet settled arrives as zero, a tiny remainder or a partial sum,
/// sometimes with positive metered consumption. Every Swedish zone uses far more
/// than 1 MWh per quarter and never drops to half its daily median, so a day with
/// any such quarter is left out.
pub fn esett(bytes: &[u8], zone: &str) -> Result<Vec<Day>, Invalid> {
    #[derive(Deserialize)]
    struct Row {
        #[serde(rename = "timestampUTC")]
        at: DateTime<Utc>,
        mba: String,
        total: Option<f64>,
        metered: Option<f64>,
    }
    let rows: Vec<Row> = serde_json::from_slice(bytes).map_err(|_| Invalid)?;
    let mut days: BTreeMap<NaiveDate, BTreeMap<DateTime<Utc>, f64>> = BTreeMap::new();
    for row in rows {
        if row.mba != zone {
            return Err(Invalid);
        }
        let date = row.at.with_timezone(&Stockholm).date_naive();
        let consuming = row.metered.is_none_or(|m| m < 0.0);
        if let Some(total) = row.total.filter(|&t| t < -1.0 && consuming) {
            days.entry(date).or_default().insert(row.at, finite(total)?);
        }
    }
    let midnight = |date: NaiveDate| {
        Stockholm
            .from_local_datetime(&date.and_time(NaiveTime::MIN))
            .earliest()
            .ok_or(Invalid)
    };
    let mut complete = Vec::new();
    for (date, quarters) in days {
        // 96 quarters, or 92 and 100 when the clocks change.
        let next = date.succ_opt().ok_or(Invalid)?;
        let expected = (midnight(next)? - midnight(date)?).num_minutes() / 15;
        if i64::try_from(quarters.len()) == Ok(expected) && !has_partial_quarter(&quarters) {
            complete.push(Day {
                date,
                gwh: -quarters.values().sum::<f64>() / 1000.0,
            });
        }
    }
    Ok(complete)
}

/// Whether a quarter is so far below the day's median that it cannot be settled.
fn has_partial_quarter(quarters: &BTreeMap<DateTime<Utc>, f64>) -> bool {
    let mut sizes: Vec<f64> = quarters.values().map(|v| -v).collect();
    sizes.sort_by(f64::total_cmp);
    match (sizes.first(), sizes.get(sizes.len() / 2)) {
        (Some(&smallest), Some(&median)) => smallest < median / 2.0,
        _ => false,
    }
}

/// JAO Nordic maximum bilateral exchange rows, keyed by interval start. Column
/// `border_A_B` is the maximum from A to B.
pub fn jao(bytes: &[u8]) -> Result<BTreeMap<DateTime<Utc>, BTreeMap<String, f64>>, Invalid> {
    #[derive(Deserialize)]
    struct Envelope {
        data: Vec<BTreeMap<String, Value>>,
    }
    let envelope: Envelope = serde_json::from_slice(bytes).map_err(|_| Invalid)?;
    let mut rows = BTreeMap::new();
    for row in envelope.data {
        let at: DateTime<Utc> = row
            .get("dateTimeUtc")
            .and_then(Value::as_str)
            .and_then(|s| s.parse().ok())
            .ok_or(Invalid)?;
        let mut columns = BTreeMap::new();
        for (name, value) in row {
            if let (Some(pair), Some(value)) = (name.strip_prefix("border_"), value.as_f64()) {
                columns.insert(pair.to_owned(), finite(value)?);
            }
        }
        rows.insert(at, columns);
    }
    Ok(rows)
}

/// Statistics Sweden table TAB78, total use (`Användning`) per bidding zone.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Monthly {
    /// `YYYYMmm`, oldest first.
    pub months: Vec<String>,
    /// GWh per zone SE1–SE4, aligned with `months`; `None` is unpublished.
    pub gwh: [Vec<Option<f64>>; 4],
}

/// A JSON-stat2 response with dimensions use × zone × content × month.
pub fn scb(bytes: &[u8]) -> Result<Monthly, Invalid> {
    #[derive(Deserialize)]
    struct Page {
        id: Vec<String>,
        size: Vec<usize>,
        value: Vec<Option<f64>>,
        dimension: BTreeMap<String, Dimension>,
    }
    #[derive(Deserialize)]
    struct Dimension {
        category: Category,
    }
    #[derive(Deserialize)]
    struct Category {
        index: BTreeMap<String, usize>,
    }
    let page: Page = serde_json::from_slice(bytes).map_err(|_| Invalid)?;
    if page.id != ["ProdAnv", "Elomrade", "ContentsCode", "Tid"] {
        return Err(Invalid);
    }
    let [1, 4, 1, count] = page.size[..] else {
        return Err(Invalid);
    };
    let index = |name: &str| page.dimension.get(name).map(|d| &d.category.index);
    let ordered = |name: &str| {
        let mut keys = vec![String::new(); index(name)?.len()];
        for (key, &position) in index(name)? {
            keys.get_mut(position)?.clone_from(key);
        }
        Some(keys)
    };
    let months = ordered("Tid").ok_or(Invalid)?;
    if ordered("ProdAnv").ok_or(Invalid)? != ["Användning"]
        || ordered("Elomrade").ok_or(Invalid)? != ["SE1", "SE2", "SE3", "SE4"]
        || months.len() != count
        || page.value.len() != 4 * count
    {
        return Err(Invalid);
    }
    let mut gwh: [Vec<Option<f64>>; 4] = Default::default();
    for (zone, values) in gwh.iter_mut().enumerate() {
        for value in &page.value[zone * count..(zone + 1) * count] {
            values.push(value.map(finite).transpose()?);
        }
    }
    Ok(Monthly { months, gwh })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interval_lengths_follow_the_points_not_the_label() {
        let start = DateTime::from_timestamp(0, 0).unwrap();
        let at = |m| start + Duration::minutes(m);
        let starts = [at(0), at(60), at(120), at(135), at(165), at(600)];
        let minutes: Vec<_> = steps(&starts, Duration::minutes(15))
            .iter()
            .map(Duration::num_minutes)
            .collect();
        assert_eq!(minutes, [60, 60, 15, 15, 30, 15]);
    }
    use serde_json::json;

    fn bytes(v: Value) -> Vec<u8> {
        serde_json::to_vec(&v).unwrap()
    }

    #[test]
    fn grid_requires_the_exact_series_and_keeps_gaps() {
        let page = |unit: &str| {
            bytes(
                json!({"entity":"SE-SE1","name":"n","provider":"entsoe","unit":unit,"resolution":"PT15M",
                "points":[{"valid_time":"2025-01-01T00:00:00Z","value":1.5},
                          {"valid_time":"2025-01-01T00:15:00Z","value":null}]}),
            )
        };
        let points = grid(&page("MW"), "SE-SE1", "n", "MW").unwrap();
        assert_eq!(points.len(), 1);
        assert_eq!(points[0].value, 1.5);
        assert_eq!(grid(&page("GW"), "SE-SE1", "n", "MW"), Err(Invalid));
        assert_eq!(grid(&page("MW"), "SE-SE2", "n", "MW"), Err(Invalid));
    }

    #[test]
    fn scb_rows_are_zone_major() {
        let category = |keys: &[&str]| {
            let index: serde_json::Map<_, _> = keys
                .iter()
                .enumerate()
                .map(|(i, k)| ((*k).to_owned(), json!(i)))
                .collect();
            json!({"category":{"index":index}})
        };
        let page = |use_code: &str| {
            bytes(
                json!({"id":["ProdAnv","Elomrade","ContentsCode","Tid"],"size":[1,4,1,2],
                "value":[1,2,3,4,5,6,7,null],
                "dimension":{"ProdAnv":category(&[use_code]),"Elomrade":category(&["SE1","SE2","SE3","SE4"]),
                    "ContentsCode":category(&["x"]),"Tid":category(&["2025M01","2025M02"])}}),
            )
        };
        let monthly = scb(&page("Användning")).unwrap();
        assert_eq!(monthly.months, ["2025M01", "2025M02"]);
        assert_eq!(monthly.gwh[1], [Some(3.0), Some(4.0)]);
        assert_eq!(monthly.gwh[3], [Some(7.0), None]);
        assert_eq!(scb(&page("Produktion")), Err(Invalid));
    }

    #[test]
    fn elpriset_converts_to_mwh() {
        let points = elpriset(&bytes(json!([{"EUR_per_kWh":0.05,"SEK_per_kWh":0.5,
            "time_start":"2025-01-01T00:00:00+01:00","time_end":"2025-01-01T00:15:00+01:00"}])))
        .unwrap();
        assert!((points[0].value - 50.0).abs() < 1e-9);
    }

    #[test]
    fn svk_signs_by_canonical_direction_and_keeps_latest() {
        let row = |from: &str, to: &str, at: &str, power: Value| json!({"from_bidding_zone":from,"to_bidding_zone":to,"start_time_utc":at,"power_unit":"MW","power":power});
        let flows = svk(&bytes(json!({"success":true,"result":{"records":[
            row("SE3","SE4","2025-01-01T00:00:00",json!(10.0)),
            row("SE4","SE3","2025-01-01T00:15:00",json!(20.0)),
            row("DELU","SE4","2025-01-01T00:15:00",json!(5.0)),
            row("SE1","SE2","2025-01-01T00:15:00",Value::Null),
            row("DK1","DK2","2025-01-01T00:15:00",json!(1.0)),
        ]}})))
        .unwrap();
        assert_eq!(flows[&("SE3", "SE4")].mw, -20.0);
        assert_eq!(flows[&("SE4", "DE")].mw, -5.0);
        assert!(!flows.contains_key(&("SE1", "SE2")));
        assert_eq!(flows.len(), 2);
    }

    #[test]
    fn fingrid_flips_sign_and_keeps_latest() {
        let row =
            |id: u32, at: &str, value: Value| json!({"datasetId":id,"startTime":at,"value":value});
        let flows = fingrid(&bytes(json!({"data":[
            row(60,"2025-01-01T00:15:00.000Z",json!(-20.0)),
            row(60,"2025-01-01T00:00:00.000Z",json!(-10.0)),
            row(61,"2025-01-01T00:00:00.000Z",json!(5.0)),
            row(61,"2025-01-01T00:15:00.000Z",Value::Null),
        ]})))
        .unwrap();
        assert_eq!(flows[&("SE1", "FI")].mw, 20.0);
        assert_eq!(flows[&("SE3", "FI")].mw, -5.0);
        assert_eq!(
            fingrid(&bytes(
                json!({"data":[row(24,"2025-01-01T00:00:00Z",json!(1.0))]})
            )),
            Err(Invalid)
        );
    }

    #[test]
    fn energinet_keeps_import_sign_as_sweden_to_denmark() {
        let flows = energinet(&bytes(
            json!({"dataset":"ElectricityProdex5MinRealtime","records":[
                {"Minutes5UTC":"2025-01-01T00:05:00","PriceArea":"DK1","ExchangeSweden":-7.0},
                {"Minutes5UTC":"2025-01-01T00:00:00","PriceArea":"DK1","ExchangeSweden":-9.0},
                {"Minutes5UTC":"2025-01-01T00:00:00","PriceArea":"DK2","ExchangeSweden":3.0},
            ]}),
        ))
        .unwrap();
        assert_eq!(flows[&("SE3", "DK1")].mw, -7.0);
        assert_eq!(flows[&("SE4", "DK2")].mw, 3.0);
    }

    #[test]
    fn esett_sums_only_complete_days() {
        let start: DateTime<Utc> = "2024-12-31T23:00:00Z".parse().unwrap();
        let rows: Vec<Value> = (0..192)
            .map(|i| {
                // The second day ends with one unsettled quarter.
                json!({"timestampUTC": start + Duration::minutes(15 * i), "mba":"SE1",
                    "total": if i == 191 { -0.001 } else { -10.0 }})
            })
            .collect();
        let days = esett(&bytes(json!(rows)), "SE1").unwrap();
        assert_eq!(days.len(), 1);
        assert_eq!(days[0].date.to_string(), "2025-01-01");
        assert!((days[0].gwh - 0.96).abs() < 1e-9);
        assert_eq!(esett(&bytes(json!(rows)), "SE2"), Err(Invalid));
    }

    #[test]
    fn esett_leaves_out_days_with_partly_settled_quarters() {
        let start: DateTime<Utc> = "2024-12-31T23:00:00Z".parse().unwrap();
        for (total, metered) in [(-8.0, 3.0), (-3.0, -3.0)] {
            let rows: Vec<Value> = (0..96)
                .map(|i| {
                    let (total, metered) = if i == 50 {
                        (total, metered)
                    } else {
                        (-10.0, -4.0)
                    };
                    json!({"timestampUTC": start + Duration::minutes(15 * i), "mba":"SE1",
                        "total": total, "metered": metered})
                })
                .collect();
            assert_eq!(esett(&bytes(json!(rows)), "SE1").unwrap(), []);
        }
    }

    #[test]
    fn jao_reads_directional_columns() {
        let rows = jao(&bytes(
            json!({"data":[{"id":1,"dateTimeUtc":"2025-01-01T00:00:00Z",
            "lastModifiedOn":"2024-12-31T00:00:00","border_SE1_SE2":100.0,"border_SE2_SE1":null}]}),
        ))
        .unwrap();
        let columns = rows.values().next().unwrap();
        assert_eq!(columns.get("SE1_SE2"), Some(&100.0));
        assert!(!columns.contains_key("SE2_SE1"));
    }
}
