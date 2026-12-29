//! Pure, unactivated parser candidate for OMIE's public day-ahead files.
//!
//! Wire format: OMIE public file specification v1.38, section 5.1.1.1:
//! https://www.omie.es/sites/default/files/2026-09/formato_ficheros_inf_pub_138.pdf#page=14
//! The table describes nonnegative values but modern auctions can clear at
//! negative prices, which are preserved rather than clipped.
//! This module neither obtains nor grants data rights. It performs no I/O,
//! persistence, export or currency conversion. Market positions are normalized
//! using the Europe/Madrid calendar; original date and positions are retained.
//! A future adapter must pass its rights gate before those operations.

use crate::domain::{Interval, Quantity};
use chrono::{DateTime, Duration, NaiveDate, TimeZone, Utc};
use chrono_tz::Europe::Madrid;
use std::{error::Error, fmt};

const MAX_FILE_BYTES: usize = 32 * 1024;
const QUARTER_HOUR_DELIVERY: u32 = 20251001;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MarketDayLength {
    Spring23,
    Normal24,
    Autumn25,
}

impl MarketDayLength {
    const fn hours(self) -> usize {
        match self {
            Self::Spring23 => 23,
            Self::Normal24 => 24,
            Self::Autumn25 => 25,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct OmieDayAheadRow {
    /// Original 1-based position in the Madrid market delivery day.
    pub period: u16,
    pub interval: Interval,
    /// Source decimal price, represented exactly as thousandths of EUR/MWh.
    pub portugal_price_milli_per_mwh: i64,
    /// Source decimal price, represented exactly as thousandths of EUR/MWh.
    pub spain_price_milli_per_mwh: i64,
}

#[derive(Clone, PartialEq, Eq)]
pub struct OmieDayAheadFile {
    /// The original market delivery date (YYYYMMDD), not a UTC date.
    pub date: u32,
    pub revision: u32,
    pub resolution_minutes: u16,
    pub rows: Vec<OmieDayAheadRow>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParseError {
    InvalidFilename,
    InvalidDate,
    InvalidMarketCalendar,
    Oversize,
    InvalidEncoding,
    InvalidHeader,
    MissingTerminator,
    InvalidRow { line: usize },
    WrongDeliveryDate { line: usize },
    InvalidPeriod { line: usize },
    InvalidPrice { line: usize },
    IncorrectPeriodCount { expected: usize, actual: usize },
}

impl fmt::Display for ParseError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Never include upstream values or payloads in error messages.
        write!(out, "invalid OMIE day-ahead file: {self:?}")
    }
}
impl Error for ParseError {}

impl fmt::Debug for OmieDayAheadRow {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.debug_struct("OmieDayAheadRow").finish_non_exhaustive()
    }
}
impl fmt::Debug for OmieDayAheadFile {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.debug_struct("OmieDayAheadFile").finish_non_exhaustive()
    }
}
impl OmieDayAheadRow {
    /// Original source amounts, not a licence to display or serialize.
    pub fn portugal_quantity(&self) -> Quantity {
        Quantity::PriceMilliPerMwh(self.portugal_price_milli_per_mwh)
    }
    pub fn spain_quantity(&self) -> Quantity {
        Quantity::PriceMilliPerMwh(self.spain_price_milli_per_mwh)
    }
}
fn market_bounds(date: u32) -> Result<(DateTime<Utc>, DateTime<Utc>), ParseError> {
    let day = NaiveDate::from_ymd_opt((date / 10_000) as i32, date / 100 % 100, date % 100)
        .ok_or(ParseError::InvalidDate)?;
    let next = day.succ_opt().ok_or(ParseError::InvalidMarketCalendar)?;
    let midnight = |day: NaiveDate| {
        day.and_hms_opt(0, 0, 0)
            .and_then(|local| Madrid.from_local_datetime(&local).single())
            .map(|local| local.with_timezone(&Utc))
            .ok_or(ParseError::InvalidMarketCalendar)
    };
    Ok((midnight(day)?, midnight(next)?))
}
/// Parse an entire file, verifying the provided day length against Madrid local
/// midnights. Never infer length from rows; positions map monotonically in UTC,
/// including the repeated autumn hour and omitted spring hour. No publication
/// permission, source fetch, correction ordering, or export is implied.
///
/// Both documented filename variants contain the same PT and ES values; a
/// future adapter should select only one to avoid double ingestion.
pub fn parse_day_ahead(
    filename: &str,
    bytes: &[u8],
    day_length: MarketDayLength,
) -> Result<OmieDayAheadFile, ParseError> {
    let (header, stem) = if let Some(stem) = filename.strip_prefix("marginalpdbcpt_") {
        ("MARGINALPDBCPT;", stem)
    } else if let Some(stem) = filename.strip_prefix("marginalpdbc_") {
        ("MARGINALPDBC;", stem)
    } else {
        return Err(ParseError::InvalidFilename);
    };
    let (date_text, revision_text) = stem.split_once('.').ok_or(ParseError::InvalidFilename)?;
    if date_text.len() != 8 || !digits(date_text) || !digits(revision_text) {
        return Err(ParseError::InvalidFilename);
    }
    let date: u32 = date_text.parse().map_err(|_| ParseError::InvalidDate)?;
    if !valid_date(date) {
        return Err(ParseError::InvalidDate);
    }
    let revision: u32 = revision_text
        .parse()
        .map_err(|_| ParseError::InvalidFilename)?;
    if revision == 0 {
        return Err(ParseError::InvalidFilename);
    }

    let resolution_minutes = if date < QUARTER_HOUR_DELIVERY { 60 } else { 15 };
    let (start, end) = market_bounds(date)?;
    if (end - start).num_seconds() != (day_length.hours() as i64) * 3600 {
        return Err(ParseError::InvalidMarketCalendar);
    }
    let expected = day_length.hours() * 60 / usize::from(resolution_minutes);
    if bytes.len() > MAX_FILE_BYTES {
        return Err(ParseError::Oversize);
    }
    let body = std::str::from_utf8(bytes).map_err(|_| ParseError::InvalidEncoding)?;
    let mut lines = body.lines().enumerate();
    match lines.next() {
        Some((_, candidate)) if candidate == header => {}
        _ => return Err(ParseError::InvalidHeader),
    }
    let mut rows = Vec::with_capacity(expected);
    let mut terminated = false;
    for (index, line) in lines {
        let line_number = index + 1;
        if terminated {
            return Err(ParseError::InvalidRow { line: line_number });
        }
        if line == "*" {
            terminated = true;
            continue;
        }
        let mut fields = line.split(';');
        let fields_array = [
            fields.next(),
            fields.next(),
            fields.next(),
            fields.next(),
            fields.next(),
            fields.next(),
        ];
        let [
            Some(year),
            Some(month),
            Some(day),
            Some(period),
            Some(pt),
            Some(es),
        ] = fields_array
        else {
            return Err(ParseError::InvalidRow { line: line_number });
        };
        if fields.next() != Some("") || fields.next().is_some() {
            return Err(ParseError::InvalidRow { line: line_number });
        }
        if year.len() != 4
            || !(1..=2).contains(&month.len())
            || !(1..=2).contains(&day.len())
            || !digits(year)
            || !digits(month)
            || !digits(day)
        {
            return Err(ParseError::InvalidRow { line: line_number });
        }
        let row_year = year
            .parse::<u32>()
            .map_err(|_| ParseError::InvalidRow { line: line_number })?;
        let row_month = month
            .parse::<u32>()
            .map_err(|_| ParseError::InvalidRow { line: line_number })?;
        let row_day = day
            .parse::<u32>()
            .map_err(|_| ParseError::InvalidRow { line: line_number })?;
        let row_date = row_year * 10_000 + row_month * 100 + row_day;
        if row_date != date {
            return Err(ParseError::WrongDeliveryDate { line: line_number });
        }
        let row_period = period
            .parse::<u16>()
            .ok()
            .filter(|value| digits(period) && usize::from(*value) == rows.len() + 1)
            .filter(|value| usize::from(*value) <= expected)
            .ok_or(ParseError::InvalidPeriod { line: line_number })?;
        let seconds = i64::from(resolution_minutes) * 60;
        let period_start = start + Duration::seconds((i64::from(row_period) - 1) * seconds);
        let interval = Interval::new(period_start, period_start + Duration::seconds(seconds))
            .map_err(|_| ParseError::InvalidMarketCalendar)?;
        rows.push(OmieDayAheadRow {
            period: row_period,
            interval,
            portugal_price_milli_per_mwh: parse_price(pt)
                .ok_or(ParseError::InvalidPrice { line: line_number })?,
            spain_price_milli_per_mwh: parse_price(es)
                .ok_or(ParseError::InvalidPrice { line: line_number })?,
        });
    }
    if !terminated {
        return Err(ParseError::MissingTerminator);
    }
    if rows.len() != expected {
        return Err(ParseError::IncorrectPeriodCount {
            expected,
            actual: rows.len(),
        });
    }
    Ok(OmieDayAheadFile {
        date,
        revision,
        resolution_minutes,
        rows,
    })
}

fn digits(value: &str) -> bool {
    !value.is_empty() && value.bytes().all(|character| character.is_ascii_digit())
}

fn valid_date(value: u32) -> bool {
    let (year, month, day) = (value / 10_000, value / 100 % 100, value % 100);
    year >= 1000 && NaiveDate::from_ymd_opt(year as i32, month, day).is_some()
}

/// Section 5.1.1.1 documents two decimal places. Accept fewer places, zero,
/// and negative values. Reject any precision loss, non-finite value or
/// numeric syntax outside this exact decimal representation.
fn parse_price(text: &str) -> Option<i64> {
    let (negative, unsigned) = match text.strip_prefix('-') {
        Some(unsigned) => (true, unsigned),
        None => (false, text),
    };
    let (whole, fraction) = match unsigned.split_once('.') {
        Some((whole, fraction)) if (1..=2).contains(&fraction.len()) && digits(fraction) => {
            (whole, Some(fraction))
        }
        Some(_) => return None,
        None => (unsigned, None),
    };
    if !digits(whole) || whole.len() > 5 {
        return None;
    }
    let whole = whole.parse::<i64>().ok()?;
    let fraction = match fraction {
        Some(fraction) => {
            fraction.parse::<i64>().ok()? * if fraction.len() == 1 { 100 } else { 10 }
        }
        None => 0,
    };
    let milli = whole * 1000 + fraction;
    Some(if negative { -milli } else { milli })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn utc_market_midnights_dst_and_safe_debug() {
        for (date, length, count, begin, end) in [
            (
                20260329,
                MarketDayLength::Spring23,
                92,
                "2026-03-28T23:00:00+00:00",
                "2026-03-29T22:00:00+00:00",
            ),
            (
                20261025,
                MarketDayLength::Autumn25,
                100,
                "2026-10-24T22:00:00+00:00",
                "2026-10-25T23:00:00+00:00",
            ),
        ] {
            let data = fixture(date, count, "MARGINALPDBC;");
            let name = format!("marginalpdbc_{date}.1");
            let file = parse_day_ahead(&name, data.as_bytes(), length).unwrap();
            assert_eq!(
                file.rows.first().unwrap().interval.start().to_rfc3339(),
                begin
            );
            assert_eq!(file.rows.last().unwrap().interval.end().to_rfc3339(), end);
            assert!(
                file.rows
                    .windows(2)
                    .all(|pair| pair[0].interval.end() == pair[1].interval.start())
            );
            assert_eq!(
                file.rows[0].portugal_quantity(),
                Quantity::PriceMilliPerMwh(-7150)
            );
            assert_eq!(format!("{file:?}"), "OmieDayAheadFile { .. }");
            assert_eq!(format!("{:?}", file.rows[0]), "OmieDayAheadRow { .. }");
            assert_eq!(
                parse_day_ahead(&name, data.as_bytes(), MarketDayLength::Normal24),
                Err(ParseError::InvalidMarketCalendar)
            );
        }
    }
    // Independently invented values, never captured market prices.
    fn fixture(date: u32, rows: usize, header: &str) -> String {
        let mut file = format!("{header}\r\n");
        for period in 1..=rows {
            file.push_str(&format!(
                "{};{:02};{:02};{};-7.15;101.20;\r\n",
                date / 10_000,
                date / 100 % 100,
                date % 100,
                period
            ));
        }
        file.push_str("*\r\n");
        file
    }

    #[test]
    fn native_resolution_and_explicit_calendar_lengths() {
        for (date, length, count, resolution) in [
            (20250929, MarketDayLength::Normal24, 24, 60),
            (20251001, MarketDayLength::Normal24, 96, 15),
            (20260329, MarketDayLength::Spring23, 92, 15),
            (20261025, MarketDayLength::Autumn25, 100, 15),
            (20241027, MarketDayLength::Autumn25, 25, 60),
        ] {
            let file = parse_day_ahead(
                &format!("marginalpdbc_{date}.2"),
                fixture(date, count, "MARGINALPDBC;").as_bytes(),
                length,
            )
            .unwrap();
            assert_eq!(file.date, date);
            assert_eq!(file.revision, 2);
            assert_eq!(file.resolution_minutes, resolution);
            assert_eq!(file.rows.len(), count);
            assert_eq!(file.rows[0].portugal_price_milli_per_mwh, -7150);
            assert_eq!(file.rows[0].spain_price_milli_per_mwh, 101_200);
            assert_eq!(usize::from(file.rows[count - 1].period), count);
        }
    }

    #[test]
    fn duplicated_format_same_values() {
        let es = parse_day_ahead(
            "marginalpdbc_20261229.1",
            fixture(20261229, 96, "MARGINALPDBC;").as_bytes(),
            MarketDayLength::Normal24,
        )
        .unwrap();
        let pt = parse_day_ahead(
            "marginalpdbcpt_20261229.1",
            fixture(20261229, 96, "MARGINALPDBCPT;").as_bytes(),
            MarketDayLength::Normal24,
        )
        .unwrap();
        assert_eq!(es, pt);
    }

    #[test]
    fn complete_synthetic_prices() {
        for (input, milli) in [
            ("0", 0),
            ("0.0", 0),
            ("0.01", 10),
            ("-0.01", -10),
            ("100.2", 100_200),
            ("-99999.99", -99_999_990),
        ] {
            assert_eq!(parse_price(input), Some(milli));
        }
        for invalid in [
            "1.005",
            "1,20",
            "NaN",
            "Infinity",
            "+2",
            "1e3",
            "",
            "1.",
            ".2",
            "100000.00",
            "-",
            "1.2.3",
            " 1",
        ] {
            assert_eq!(parse_price(invalid), None);
        }
    }

    #[test]
    fn validates_file_identity_before_rows() {
        let body = fixture(20261229, 96, "MARGINALPDBC;");
        for filename in [
            "../marginalpdbc_20261229.1",
            "marginalpdbc_20261229.0",
            "marginalpdbc_20261229.1.extra",
            "marginalpdbc_20261229.",
            "marginalpdbc_20261229.-1",
        ] {
            assert_eq!(
                parse_day_ahead(filename, body.as_bytes(), MarketDayLength::Normal24),
                Err(ParseError::InvalidFilename)
            );
        }
        assert_eq!(
            parse_day_ahead(
                "marginalpdbc_20260229.1",
                body.as_bytes(),
                MarketDayLength::Normal24
            ),
            Err(ParseError::InvalidDate)
        );
        assert_eq!(
            parse_day_ahead(
                "marginalpdbcpt_20261229.1",
                body.as_bytes(),
                MarketDayLength::Normal24
            ),
            Err(ParseError::InvalidHeader)
        );
    }

    #[test]
    fn rejects_missing_or_duplicate_periods_and_wrong_date() {
        let filename = "marginalpdbc_20261229.1";
        let body = fixture(20261229, 95, "MARGINALPDBC;");
        assert_eq!(
            parse_day_ahead(filename, body.as_bytes(), MarketDayLength::Normal24),
            Err(ParseError::IncorrectPeriodCount {
                expected: 96,
                actual: 95
            })
        );
        let duplicate = body.replacen("2026;12;29;2;", "2026;12;29;1;", 1);
        assert_eq!(
            parse_day_ahead(filename, duplicate.as_bytes(), MarketDayLength::Normal24),
            Err(ParseError::InvalidPeriod { line: 3 })
        );
        let skipped = body.replacen("2026;12;29;2;", "2026;12;29;3;", 1);
        assert_eq!(
            parse_day_ahead(filename, skipped.as_bytes(), MarketDayLength::Normal24),
            Err(ParseError::InvalidPeriod { line: 3 })
        );
        let changed = body.replacen("2026;12;29;1;", "2026;12;30;1;", 1);
        assert_eq!(
            parse_day_ahead(filename, changed.as_bytes(), MarketDayLength::Normal24),
            Err(ParseError::WrongDeliveryDate { line: 2 })
        );
    }

    #[test]
    fn rejects_malformed_payloads_without_echoing_prices() {
        let filename = "marginalpdbc_20261229.1";
        let body = fixture(20261229, 96, "MARGINALPDBC;");
        let truncated = body.trim_end_matches("*\r\n");
        assert_eq!(
            parse_day_ahead(filename, truncated.as_bytes(), MarketDayLength::Normal24),
            Err(ParseError::MissingTerminator)
        );
        let extra = format!("{body}unexpected\n");
        assert_eq!(
            parse_day_ahead(filename, extra.as_bytes(), MarketDayLength::Normal24),
            Err(ParseError::InvalidRow { line: 99 })
        );
        let bad = body.replacen("-7.15", "secretvalue", 1);
        let error =
            parse_day_ahead(filename, bad.as_bytes(), MarketDayLength::Normal24).unwrap_err();
        assert_eq!(error, ParseError::InvalidPrice { line: 2 });
        assert!(!error.to_string().contains("secretvalue"));
        assert_eq!(
            parse_day_ahead(
                filename,
                &vec![0; MAX_FILE_BYTES + 1],
                MarketDayLength::Normal24
            ),
            Err(ParseError::Oversize)
        );
        assert_eq!(
            parse_day_ahead(filename, &[0xff], MarketDayLength::Normal24),
            Err(ParseError::InvalidEncoding)
        );
    }
}
