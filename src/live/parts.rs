//! Germany's production from the control areas of its four grid operators. ENTSO-E
//! has no national figure for a type while one of them does not report it; the sum
//! of the others is then closer to the truth than nothing.
use super::entsoe::{self, Points, Request};
use super::net::{Fetch, allowed_in};
use super::parse::steps;
use super::power::GENERATION_HOURS;
use crate::rights::Credit;
use crate::rights::private_live::PRIVATE_LIVE_POWER_SCOPE;
use crate::store::{Answer, Area, Key, Measure, Store, Value};
use chrono::{DateTime, Duration, Utc};
use futures_util::{StreamExt, stream};
use serde::Serialize;
use std::{
    collections::{BTreeMap, HashSet},
    sync::{Arc, Mutex},
};
use ts_rs::TS;

pub(super) const ZONE: &str = "DE_LU";
const SOURCE: &str = "entsoe";
const TTL: Duration = Duration::minutes(15);
const RETRY: Duration = Duration::minutes(5);
/// How long a page waits before it asks again while the operators are read.
const WAIT: Duration = Duration::seconds(5);
/// ENTSO-E often takes tens of seconds.
const AT_ONCE: usize = 4;
/// An operator this far behind the first is taken as not reporting, or it would
/// hold the sum back.
const BEHIND: Duration = Duration::hours(3);
/// A national figure older than this is taken as no longer reported.
const LATE: Duration = Duration::hours(4);
/// A sum older than this is not shown as what is produced now.
const OLD: Duration = Duration::hours(6);
/// An operator is only said to be missing when it was asked this recently.
const ASKED: Duration = Duration::hours(1);

/// Name, area in the database, and ENTSO-E's code for the control area.
type Operator = (&'static str, &'static str, &'static str);
const HERTZ: Operator = ("50Hertz", "DE_50HERTZ", "10YDE-VE-------2");
const AMPRION: Operator = ("Amprion", "DE_AMPRION", "10YDE-RWENET---I");
const TENNET: Operator = ("TenneT", "DE_TENNET", "10YDE-EON------1");
const TRANSNET: Operator = ("TransnetBW", "DE_TRANSNETBW", "10YDE-ENBW-----N");
/// Type, ENTSO-E's code for it, and the operators that have any.
const TYPES: [(&str, &str, &[Operator]); 3] = [
    ("solar", "B16", &[HERTZ, AMPRION, TENNET, TRANSNET]),
    ("wind_offshore", "B18", &[HERTZ, TENNET]),
    ("wind_onshore", "B19", &[HERTZ, AMPRION, TENNET, TRANSNET]),
];

#[derive(Clone, Debug, PartialEq, Serialize, TS)]
#[ts(rename = "PartialSeries")]
pub(super) struct Partial {
    #[serde(rename = "type")]
    pub(super) kind: String,
    /// What the others produced together, only for intervals that all have,
    /// from where the national figure ends.
    pub(super) points: Vec<Value>,
    /// Who is left out. Empty when the sum is all there is.
    pub(super) missing: Vec<&'static str>,
}

#[derive(Default)]
pub(super) struct Sums {
    pub(super) partial: Vec<Partial>,
    /// Until the operators are to be read again, if there is a need.
    pub(super) left: Option<Duration>,
    pub(super) credit: Option<Credit>,
}

pub(super) struct Parts {
    fetch: Fetch,
    store: Store,
    /// Whether there is a token to ask ENTSO-E with.
    keyed: bool,
    reading: Mutex<bool>,
}

fn credit() -> Option<Credit> {
    allowed_in(PRIVATE_LIVE_POWER_SCOPE, SOURCE, "generation")
}
fn job(kind: &str, area: &str) -> String {
    format!("production/generation/{area}/{kind}")
}

/// Adds up the operators that keep up with the one that has come furthest.
fn sum(all: Vec<(&'static str, Vec<Value>)>) -> Option<(Vec<Value>, Vec<&'static str>)> {
    let last = |values: &[Value]| values.last().map(|v| v.end);
    let newest = all.iter().filter_map(|(_, values)| last(values)).max()?;
    let (reporting, missing): (Vec<_>, Vec<_>) = all
        .into_iter()
        .partition(|(_, values)| last(values).is_some_and(|end| newest - end <= BEHIND));
    let mut sums: BTreeMap<(DateTime<Utc>, DateTime<Utc>), (usize, f64)> = BTreeMap::new();
    for value in reporting.iter().flat_map(|(_, values)| values) {
        let sum = sums.entry((value.start, value.end)).or_default();
        sum.0 += 1;
        sum.1 += value.value;
    }
    let points: Vec<Value> = sums
        .into_iter()
        .filter(|(_, (count, _))| *count == reporting.len())
        .map(|((start, end), (_, value))| Value::new(start, end, value))
        .collect();
    let missing = missing.into_iter().map(|(name, _)| name).collect();
    (!points.is_empty()).then_some((points, missing))
}

impl Parts {
    pub(super) fn new(fetch: Fetch, store: Store, keyed: bool) -> Self {
        Self {
            fetch,
            store,
            keyed,
            reading: Mutex::new(false),
        }
    }

    /// The sums for the types that `national` does not have, or whose newest
    /// interval there, which it gives the end of, is long past. They are read in
    /// the background, since ENTSO-E is slow.
    pub(super) async fn instead_of(
        self: &Arc<Self>,
        national: &[(&str, DateTime<Utc>)],
        now: DateTime<Utc>,
    ) -> Result<Sums, sqlx::Error> {
        let Some(credit) = credit() else {
            return Ok(Sums::default());
        };
        let newest = |kind: &str| national.iter().find(|n| n.0 == kind).map(|n| n.1);
        let lacking = || {
            let late = |kind| newest(kind).is_none_or(|end| now - end > LATE);
            TYPES.iter().filter(move |(kind, ..)| late(kind))
        };
        type Due = (&'static str, &'static str, &'static str, &'static str);
        let mut due: Vec<Due> = Vec::new();
        let mut asked = HashSet::new();
        let mut left: Option<Duration> = None;
        for &(kind, code, operators) in lacking() {
            for &(name, area, eic) in operators {
                let read = self.store.fetched(&job(kind, area)).await?;
                if read.is_some_and(|r| now - r.attempted <= ASKED) {
                    asked.insert((kind, name));
                }
                if !self.keyed {
                    continue;
                }
                let wait = read.map_or(Duration::zero(), |r| r.left(now, TTL, RETRY));
                left = Some(left.map_or(wait, |l| l.min(wait)));
                if wait.is_zero() {
                    due.push((kind, code, area, eic));
                }
            }
        }
        // Told as it was before looking, so that what arrives meanwhile is asked
        // for again.
        let (begin, reading) = {
            let mut reading = self.reading.lock().expect("never held across a panic");
            let begin = !due.is_empty() && !*reading;
            *reading |= begin;
            (begin, *reading)
        };
        if begin {
            let parts = self.clone();
            tokio::spawn(async move {
                let _done = Done(&parts);
                let reads: Vec<_> = due
                    .iter()
                    .map(|&(kind, code, area, eic)| parts.read(kind, code, area, eic, now))
                    .collect();
                let reads: Vec<_> = stream::iter(reads).buffered(AT_ONCE).collect().await;
                // Together, or an operator that has only not been read yet
                // would be told to be missing.
                for (kind, area, points) in reads {
                    parts.keep(kind, area, points, now).await;
                }
            });
        }
        let from = now - Duration::hours(GENERATION_HOURS);
        let mut partial = Vec::new();
        for &(kind, _, operators) in lacking() {
            let mut all = Vec::new();
            for &(name, area, _) in operators {
                let area = Area::Zone(area.to_owned());
                let found = self.store.read(Measure::Generation, &area, from, now);
                let own = found.await?.into_iter().find(|s| s.variant == kind);
                let mut values = own.map_or(Vec::new(), |s| s.values);
                values.retain(|v| v.start >= from);
                all.push((name, values));
            }
            let Some((mut points, mut missing)) = sum(all) else {
                continue;
            };
            let end = points.last().map_or(from, |p| p.end);
            // One that has not been asked lately is not known to be missing.
            let known = missing.iter().all(|&name| asked.contains(&(kind, name)));
            let ahead = newest(kind).is_none_or(|national| end - national > BEHIND);
            if now - end > OLD || !known || !ahead {
                continue;
            }
            // It goes on where the national figure ends.
            if let Some(national) = newest(kind) {
                points.retain(|p| p.start >= national);
            }
            // It is in the zone, but in no German operator's area.
            if missing.is_empty() && kind != "wind_offshore" {
                missing.push("Luxembourg");
            }
            partial.push(Partial {
                kind: kind.into(),
                points,
                missing,
            });
        }
        Ok(Sums {
            credit: (!partial.is_empty()).then_some(credit),
            partial,
            left: if reading { Some(WAIT) } else { left },
        })
    }

    async fn read(
        &self,
        kind: &'static str,
        code: &'static str,
        area: &'static str,
        eic: &'static str,
        now: DateTime<Utc>,
    ) -> (&'static str, &'static str, Option<Points>) {
        let request = Request::Generation {
            zone: eic,
            kind: code,
        };
        let from = now - Duration::hours(GENERATION_HOURS);
        // The request is cut to whole hours.
        let points = entsoe::read(&self.fetch, request, from, now + Duration::hours(1)).await;
        (kind, area, points)
    }

    /// `now` is when the reading began, so that it is due with the page's next ask.
    async fn keep(&self, kind: &str, area: &str, points: Option<Points>, now: DateTime<Utc>) {
        let job = job(kind, area);
        let Some(points) = points else {
            return self.store.save_failure(&job, now).await;
        };
        let starts: Vec<_> = points.keys().copied().collect();
        let lengths = steps(&starts, Duration::minutes(15));
        let values = points
            .into_iter()
            .zip(lengths)
            .map(|((start, (_, value)), length)| Value::new(start, start + length, value));
        let key = Key {
            measure: Measure::Generation,
            area: Area::Zone(area.to_owned()),
            variant: kind.to_owned(),
            source: SOURCE,
            unit: "MW",
        };
        let answer = Answer::new(&job, vec![(key, values.collect())]);
        self.store.save(answer, now).await;
    }
}

/// Ends the reading when dropped, also after a panic.
struct Done<'a>(&'a Parts);
impl Drop for Done<'_> {
    fn drop(&mut self) {
        if let Ok(mut reading) = self.0.reading.lock() {
            *reading = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::live::entsoe::tests::{MW, period, point};
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn at(quarter: i64) -> DateTime<Utc> {
        DateTime::UNIX_EPOCH + Duration::minutes(15) * quarter as i32
    }
    fn quarters(range: std::ops::Range<i64>, value: f64) -> Vec<Value> {
        range.map(|q| Value::new(at(q), at(q + 1), value)).collect()
    }

    #[test]
    fn only_intervals_that_all_who_report_have_are_added_up() {
        let all = vec![
            ("a", quarters(0..100, 10.0)),
            ("b", quarters(2..98, 1.0)),
            ("far behind", quarters(0..80, 5.0)),
            ("silent", Vec::new()),
        ];
        let (points, missing) = sum(all).unwrap();
        assert_eq!(missing, ["far behind", "silent"]);
        assert_eq!((points[0].start, points.len()), (at(2), 96));
        assert!(points.iter().all(|p| p.value == 11.0));
        assert_eq!(sum(vec![("silent", Vec::new())]), None);
    }

    /// The operator `silent` has nothing and `failing` does not answer. The others
    /// have 100 MW for four hours, until `ago` hours ago.
    fn answers(
        calls: Arc<AtomicUsize>,
        silent: &'static str,
        failing: &'static str,
        ago: i64,
    ) -> Fetch {
        Arc::new(move |url: reqwest::Url| {
            calls.fetch_add(1, Ordering::SeqCst);
            let asked = |key: &str| {
                let found = url.query_pairs().find(|(k, _)| k == key);
                found.unwrap().1.into_owned()
            };
            let (zone, kind) = (asked("in_Domain"), asked("psrType"));
            let hour = |hours| {
                let at = Utc::now() - Duration::hours(hours);
                at.format("%Y-%m-%dT%H:00Z").to_string()
            };
            let series = |side: &str, value| {
                format!(
                    "<TimeSeries><{side}BiddingZone_Domain.mRID>{zone}</{side}BiddingZone_Domain.mRID>{MW}<curveType>A03</curveType><MktPSRType><psrType>{kind}</psrType></MktPSRType>{}</TimeSeries>",
                    period(
                        &hour(ago + 4),
                        &hour(ago),
                        "PT15M",
                        &point(1, "quantity", value)
                    )
                )
            };
            let body = match zone == silent {
                true => "<Acknowledgement_MarketDocument><Reason><code>999</code></Reason></Acknowledgement_MarketDocument>".to_owned(),
                // What a plant uses itself is not production.
                false => format!("<GL_MarketDocument>{}{}</GL_MarketDocument>", series("out", 7.0), series("in", 100.0)),
            };
            let body = (zone != failing).then(|| body.into_bytes());
            Box::pin(async move { body })
        })
    }
    fn fake(calls: Arc<AtomicUsize>) -> Fetch {
        answers(calls, TENNET.2, "", 1)
    }

    async fn settled(parts: &Arc<Parts>, national: &[(&str, DateTime<Utc>)]) -> Vec<Partial> {
        loop {
            let found = parts.instead_of(national, Utc::now()).await.unwrap();
            if found.left != Some(WAIT) {
                return found.partial;
            }
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
    }
    fn told(found: &[Partial]) -> Vec<(&str, f64, Vec<&str>)> {
        let told = found.iter();
        told.map(|p| (p.kind.as_str(), p.points[0].value, p.missing.clone()))
            .collect()
    }
    async fn read_with(fetch: Fetch, national: &[(&str, DateTime<Utc>)]) -> Vec<Partial> {
        let store = Store::in_memory().await.unwrap();
        settled(&Arc::new(Parts::new(fetch, store, true)), national).await
    }

    #[tokio::test]
    async fn the_others_are_added_up_when_one_does_not_report() {
        let calls = Arc::new(AtomicUsize::new(0));
        let store = Store::in_memory().await.unwrap();
        let parts = Arc::new(Parts::new(fake(calls.clone()), store, true));
        let now = Utc::now();
        let found = settled(&parts, &[("solar", now), ("nuclear", now)]).await;
        assert_eq!(
            told(&found),
            [
                ("wind_offshore", 100.0, vec!["TenneT"]),
                ("wind_onshore", 300.0, vec!["TenneT"])
            ]
        );
        assert_eq!(found[0].points.len(), 16);
        assert_eq!(calls.load(Ordering::SeqCst), 6);
        settled(&parts, &[("solar", now)]).await;
        assert_eq!(calls.load(Ordering::SeqCst), 6);
    }

    #[tokio::test]
    async fn nobody_is_asked_without_a_token_or_a_need() {
        let calls = Arc::new(AtomicUsize::new(0));
        let store = Store::in_memory().await.unwrap();
        for (keyed, national) in [
            (false, &[][..]),
            (true, &TYPES.map(|t| (t.0, Utc::now()))[..]),
        ] {
            let fetch = fake(calls.clone());
            let parts = Arc::new(Parts::new(fetch, store.clone(), keyed));
            assert!(settled(&parts, national).await.is_empty());
        }
        assert_eq!(calls.load(Ordering::SeqCst), 0);
    }

    #[tokio::test]
    async fn a_sum_says_who_is_left_out_whatever_the_reason() {
        let calls = || Arc::new(AtomicUsize::new(0));
        let fetch = answers(calls(), TENNET.2, AMPRION.2, 1);
        assert_eq!(
            told(&read_with(fetch, &[]).await),
            [
                ("solar", 200.0, vec!["Amprion", "TenneT"]),
                ("wind_offshore", 100.0, vec!["TenneT"]),
                ("wind_onshore", 200.0, vec!["Amprion", "TenneT"])
            ]
        );
        // All four are still not the whole zone.
        assert_eq!(
            told(&read_with(answers(calls(), "", "", 1), &[]).await),
            [
                ("solar", 400.0, vec!["Luxembourg"]),
                ("wind_offshore", 200.0, vec![]),
                ("wind_onshore", 400.0, vec!["Luxembourg"])
            ]
        );
    }

    #[tokio::test]
    async fn a_sum_must_be_recent_and_newer_than_the_national_figure() {
        let calls = || Arc::new(AtomicUsize::new(0));
        let ended = |hours| TYPES.map(|t| (t.0, Utc::now() - Duration::hours(hours)));
        assert_eq!(read_with(fake(calls()), &ended(10)).await.len(), 3);
        assert!(read_with(fake(calls()), &ended(3)).await.is_empty());
        let late = answers(calls(), TENNET.2, "", 4);
        assert!(read_with(late, &ended(5)).await.is_empty());
        let old = answers(calls(), TENNET.2, "", 8);
        assert!(read_with(old, &[]).await.is_empty());
    }

    #[tokio::test]
    async fn an_operator_not_asked_lately_is_not_said_to_be_missing() {
        let store = Store::in_memory().await.unwrap();
        let parts = Arc::new(Parts::new(
            fake(Arc::new(AtomicUsize::new(0))),
            store,
            false,
        ));
        let points = |hours| {
            let start = Utc::now() - Duration::hours(hours);
            Some(Points::from([(start, (start, 5.0))]))
        };
        let now = Utc::now();
        let before = now - Duration::hours(2);
        parts.keep("wind_offshore", HERTZ.1, points(1), now).await;
        parts
            .keep("wind_offshore", TENNET.1, points(9), before)
            .await;
        assert!(settled(&parts, &[]).await.is_empty());
        parts.keep("wind_offshore", TENNET.1, None, now).await;
        assert_eq!(settled(&parts, &[]).await[0].missing, ["TenneT"]);
    }
}
