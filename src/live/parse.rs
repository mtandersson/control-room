//! Strict, pure parsing of the upstream pages the private view reads.
use crate::store::Value as Point;
use chrono::{DateTime, Duration, NaiveDate, NaiveDateTime, NaiveTime, TimeZone, Utc};
use chrono_tz::Europe::Stockholm;
use serde::{Deserialize, Serialize, de::IgnoredAny};
use std::collections::BTreeMap;

/// Upstream bodies and values are never put into errors.
#[derive(Debug, PartialEq, Eq)]
pub struct Invalid;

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

/// Infer a duration from neighbouring starts for source-specific formats
/// that do not declare a native duration. Grid pages do declare one and
/// must not use this heuristic to extend values through possible gaps.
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

/// Consumption up to the last whole hour. ENTSO-E gets a zone's hour in parts,
/// and until all of it is there its values can be several times too high or low.
/// They are not marked as such. Earlier gaps stay as they are.
pub(super) fn whole_hours(mut values: &[Point]) -> &[Point] {
    let hour = |v: &Point| v.start.timestamp().div_euclid(3600);
    while let Some(newest) = values.last().map(hour) {
        let (before, of_hour) = values.split_at(values.partition_point(|v| hour(v) < newest));
        // The length of a value beside a gap can reach past the hour.
        let end = (newest + 1) * 3600;
        let covered = |v: &Point| v.end.timestamp().min(end) - v.start.timestamp();
        if of_hour.iter().map(covered).sum::<i64>() >= 3600 {
            break;
        }
        values = before;
    }
    values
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
            let value = finite(r.eur_per_kwh * 1000.0)?;
            Ok(Point::new(r.time_start, r.time_end, value))
        })
        .collect()
}

/// Signed MW per border `(a, b)` and start, positive `a` → `b`.
pub type Flows = BTreeMap<(&'static str, &'static str), BTreeMap<DateTime<Utc>, f64>>;

/// Reported quarters per border from Svenska kraftnät's datastore page.
/// An unreported border stays absent; it is not zero.
pub fn svk(bytes: &[u8]) -> Result<Flows, Invalid> {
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
    let mut flows = Flows::new();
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
        // The page is newest first; of two rows for a quarter the first counts.
        flows.entry(border).or_default().entry(at).or_insert(mw);
    }
    Ok(flows)
}

/// Fingrid's measured 15-minute transmission series: dataset 60 is FI–SE1 and
/// 61 is FI–SE3. Fingrid signs positive from Finland, the reverse of
/// [`BORDERS`], so the sign is flipped.
pub fn fingrid(bytes: &[u8]) -> Result<Flows, Invalid> {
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
    let mut flows = Flows::new();
    for row in page.data {
        let border = match row.dataset {
            60 => ("SE1", "FI"),
            61 => ("SE3", "FI"),
            _ => return Err(Invalid),
        };
        let Some(value) = row.value else { continue };
        let start = flows.entry(border).or_default().entry(row.start);
        start.or_insert(finite(-value)?);
    }
    Ok(flows)
}

/// Energinet's five-minute exchange with Sweden. Positive is import to Denmark,
/// which is Sweden → Denmark and so matches [`BORDERS`]. DK2 already includes
/// Bornholm. Preliminary measurements.
pub fn energinet(bytes: &[u8]) -> Result<Flows, Invalid> {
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
    let mut flows = Flows::new();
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
        let start = flows.entry(border).or_default().entry(at);
        start.or_insert(finite(value)?);
    }
    Ok(flows)
}

/// Settled consumption of one complete day.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[cfg_attr(test, derive(utoipa::ToSchema))]
#[cfg_attr(test, schema(as = SettledDay))]
pub struct Day {
    /// The market day, in Swedish time.
    pub date: NaiveDate,
    /// Consumption over the day in GWh, a positive number.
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
    // Border names are dynamic. Non-numeric cells (including null and text)
    // are absent measurements, while arbitrary metadata must remain tolerated.
    // The date column is the one required text field, parsed as before.
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Cell {
        Number(f64),
        Text(String),
        Other(IgnoredAny),
    }
    #[derive(Deserialize)]
    struct Envelope {
        data: Vec<BTreeMap<String, Cell>>,
    }
    let envelope: Envelope = serde_json::from_slice(bytes).map_err(|_| Invalid)?;
    let mut rows = BTreeMap::new();
    for row in envelope.data {
        let at: DateTime<Utc> = row
            .get("dateTimeUtc")
            .and_then(|cell| match cell {
                Cell::Text(text) => text.parse().ok(),
                _ => None,
            })
            .ok_or(Invalid)?;
        let mut columns = BTreeMap::new();
        for (name, value) in row {
            if let (Some(pair), Cell::Number(value)) = (name.strip_prefix("border_"), value) {
                columns.insert(pair.to_owned(), finite(value)?);
            }
        }
        rows.insert(at, columns);
    }
    Ok(rows)
}

/// Statistics Sweden table TAB78, total use (`Användning`) per bidding zone.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[cfg_attr(test, derive(utoipa::ToSchema))]
#[cfg_attr(test, schema(as = MonthlyUse))]
pub struct Monthly {
    /// Months as `YYYYMmm`, such as `2025M11`, oldest first.
    pub months: Vec<String>,
    /// GWh for SE1, SE2, SE3 and SE4 in that order, each with one value per
    /// month in `months`. Null is not published.
    #[cfg_attr(test, schema(min_items = 4, max_items = 4))]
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
    use serde_json::Value;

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

    fn last(flows: &Flows, border: (&str, &str)) -> f64 {
        *flows[&border].last_key_value().unwrap().1
    }
    fn bytes(v: Value) -> Vec<u8> {
        serde_json::to_vec(&v).unwrap()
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
    fn hours_that_are_not_complete_are_left_out_at_the_end_only() {
        let quarter = |minute: i64, length: i64| {
            let start = DateTime::UNIX_EPOCH + Duration::minutes(minute);
            Point::new(start, start + Duration::minutes(length), minute as f64)
        };
        let kept = |minutes: &[i64]| {
            let values: Vec<Point> = minutes.iter().map(|&m| quarter(m, 15)).collect();
            whole_hours(&values).len()
        };
        assert_eq!(kept(&[0, 15, 30, 45]), 4);
        assert_eq!(kept(&[0, 15, 30, 45, 60, 75, 90]), 4);
        // Two such hours, and a gap in an earlier one.
        assert_eq!(kept(&[0, 15, 60, 75, 90, 105, 120, 135, 180]), 6);
        assert_eq!((kept(&[0, 15, 30]), kept(&[])), (0, 0));
        // A gap makes the value beside it look longer than it is.
        let gap = [quarter(0, 15), quarter(15, 15), quarter(45, 30)];
        assert!(whole_hours(&gap).is_empty());
        assert_eq!(whole_hours(&[quarter(0, 60)]).len(), 1);
    }

    #[test]
    fn elpriset_converts_to_mwh() {
        let points = elpriset(&bytes(json!([{"EUR_per_kWh":0.05,"SEK_per_kWh":0.5,
            "time_start":"2025-01-01T00:00:00+01:00","time_end":"2025-01-01T00:15:00+01:00"}])))
        .unwrap();
        assert!((points[0].value - 50.0).abs() < 1e-9);
    }

    #[test]
    fn svk_signs_by_canonical_direction() {
        let row = |from: &str, to: &str, at: &str, power: Value| json!({"from_bidding_zone":from,"to_bidding_zone":to,"start_time_utc":at,"power_unit":"MW","power":power});
        let flows = svk(&bytes(json!({"success":true,"result":{"records":[
            row("SE3","SE4","2025-01-01T00:00:00",json!(10.0)),
            row("SE4","SE3","2025-01-01T00:15:00",json!(20.0)),
            row("DELU","SE4","2025-01-01T00:15:00",json!(5.0)),
            row("SE1","SE2","2025-01-01T00:15:00",Value::Null),
            row("DK1","DK2","2025-01-01T00:15:00",json!(1.0)),
        ]}})))
        .unwrap();
        assert_eq!(last(&flows, ("SE3", "SE4")), -20.0);
        assert_eq!(last(&flows, ("SE4", "DE")), -5.0);
        assert!(!flows.contains_key(&("SE1", "SE2")));
        assert_eq!(flows.len(), 2);
    }

    #[test]
    fn fingrid_flips_sign_and_keeps_gaps() {
        let row =
            |id: u32, at: &str, value: Value| json!({"datasetId":id,"startTime":at,"value":value});
        let flows = fingrid(&bytes(json!({"data":[
            row(60,"2025-01-01T00:15:00.000Z",json!(-20.0)),
            row(60,"2025-01-01T00:00:00.000Z",json!(-10.0)),
            row(61,"2025-01-01T00:00:00.000Z",json!(5.0)),
            row(61,"2025-01-01T00:15:00.000Z",Value::Null),
        ]})))
        .unwrap();
        assert_eq!(last(&flows, ("SE1", "FI")), 20.0);
        assert_eq!(last(&flows, ("SE3", "FI")), -5.0);
        assert_eq!(flows[&("SE1", "FI")].len(), 2);
        assert_eq!(flows[&("SE3", "FI")].len(), 1);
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
        assert_eq!(last(&flows, ("SE3", "DK1")), -7.0);
        assert_eq!(last(&flows, ("SE4", "DK2")), 3.0);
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

    #[test]
    fn jao_keeps_dynamic_zero_and_numeric_columns_and_tolerates_mixed_metadata() {
        let rows = jao(&bytes(json!({"data":[{
            "dateTimeUtc":"2025-01-01T00:00:00Z", "id":123, "published":false,
            "metadata":{"extra":[1,null,{"note":"new format"}]}, "lastModifiedOn":"2024-12-31T23:59:00Z",
            "border_SE1_SE2":0, "border_SE2_SE1":100.5, "border_DK2_SE4":-12,
            "border_UNLISTED_NEW":99, "border_SE4_DK2":null, "border_A_B":"12",
            "border_B_C":true, "border_C_D":[], "border_D_E":{"value":123},
            "some_other_number":1e8,
        }]}))).unwrap();
        let expected = BTreeMap::from([
            ("SE1_SE2".into(), 0.0),
            ("SE2_SE1".into(), 100.5),
            ("DK2_SE4".into(), -12.0),
            ("UNLISTED_NEW".into(), 99.0),
        ]);
        assert_eq!(rows.values().next(), Some(&expected));
    }

    #[test]
    fn jao_refuses_an_invalid_timestamp_or_out_of_range_numeric_measurement() {
        for bad in [
            json!(null),
            json!(1),
            json!(true),
            json!("not a timestamp"),
            json!({}),
            json!([]),
        ] {
            assert_eq!(
                jao(&bytes(json!({"data":[{"dateTimeUtc":bad,"border_A_B":0}]}))),
                Err(Invalid)
            );
        }
        assert_eq!(
            jao(&bytes(json!({"data":[{"border_A_B":0}]}))),
            Err(Invalid)
        );
        for bad in [1e7, -1e7, 1e8] {
            assert_eq!(
                jao(&bytes(
                    json!({"data":[{"dateTimeUtc":"2025-01-01T00:00:00Z","border_A_B":0,"border_B_A":bad}]})
                )),
                Err(Invalid)
            );
        }
    }
}
