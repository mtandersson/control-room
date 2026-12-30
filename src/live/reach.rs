//! Which sources answer. A source that stops answering is named in the log once,
//! and again when it is back. Only its host and the kind of failure are ever
//! said: addresses and errors can hold a key.
use std::{
    collections::BTreeMap,
    fmt,
    sync::Mutex,
    time::{Duration, Instant},
};

/// A single request may fail for its own reasons, such as a day without
/// prices. This many say that something is wrong with the source.
const IN_A_ROW: u32 = 3;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Failure {
    Timeout,
    Connection,
    Status(u16),
    TooLarge,
    /// The answer broke off.
    Body,
}
impl Failure {
    pub(super) fn of(error: &reqwest::Error) -> Self {
        if error.is_timeout() {
            Self::Timeout
        } else if error.is_body() || error.is_decode() {
            Self::Body
        } else {
            Self::Connection
        }
    }
}
impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Timeout => f.write_str("no answer in time"),
            Self::Connection => f.write_str("no connection"),
            Self::Status(code) => write!(f, "HTTP {code}"),
            Self::TooLarge => f.write_str("the answer is too large"),
            Self::Body => f.write_str("the answer broke off"),
        }
    }
}

/// Longer than any source in trouble goes without being asked. One that is not
/// needed any more, such as a fallback, is not failing.
const FORGOTTEN: Duration = Duration::from_secs(2 * 60 * 60);

/// Failures in a row per host, and when the latest was.
pub(super) struct Reach(Mutex<BTreeMap<String, (u32, Instant)>>);

/// The process has one network.
pub(super) static REACH: Reach = Reach::new();

impl Reach {
    const fn new() -> Self {
        Self(Mutex::new(BTreeMap::new()))
    }

    /// Notes how a request went. Returns what is worth a line in the log.
    fn note(&self, host: &str, result: Result<(), Failure>, now: Instant) -> Option<String> {
        let mut failed = self.0.lock().expect("never held across a panic");
        failed.retain(|_, (_, at)| now.saturating_duration_since(*at) < FORGOTTEN);
        let Err(failure) = result else {
            let (before, _) = failed.remove(host)?;
            return (before >= IN_A_ROW).then(|| format!("{host} answers again."));
        };
        let (count, at) = failed.entry(host.to_owned()).or_insert((0, now));
        *count = count.saturating_add(1);
        *at = now;
        (*count == IN_A_ROW)
            .then(|| format!("{host} has failed {IN_A_ROW} times in a row: {failure}."))
    }

    pub(super) fn log(&self, host: &str, result: Result<(), Failure>) {
        if let Some(line) = self.note(host, result, Instant::now()) {
            eprintln!("{line}");
        }
    }

    /// How many sources do not answer.
    pub(super) fn down(&self, now: Instant) -> usize {
        let failed = self.0.lock().expect("never held across a panic");
        let recent = |at| now.saturating_duration_since(at) < FORGOTTEN;
        let failing = failed.values();
        failing
            .filter(|&&(count, at)| count >= IN_A_ROW && recent(at))
            .count()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_source_is_named_once_when_it_stops_and_once_when_it_is_back() {
        let (reach, now) = (Reach::new(), Instant::now());
        let bad = |host| reach.note(host, Err(Failure::Status(503)), now);
        assert_eq!([bad("a.example"), bad("a.example")], [None, None]);
        assert_eq!(reach.down(now), 0);
        // Another source's answer says nothing of this one.
        assert_eq!(reach.note("b.example", Ok(()), now), None);
        assert_eq!(
            bad("a.example").unwrap(),
            "a.example has failed 3 times in a row: HTTP 503."
        );
        assert_eq!(bad("a.example"), None);
        assert_eq!(reach.down(now), 1);
        assert_eq!(
            reach.note("a.example", Ok(()), now).unwrap(),
            "a.example answers again."
        );
        assert_eq!(
            (reach.note("a.example", Ok(()), now), reach.down(now)),
            (None, 0)
        );
        // A single failure and its recovery are not worth a line.
        assert_eq!(bad("a.example"), None);
        assert_eq!(reach.note("a.example", Ok(()), now), None);
    }

    #[test]
    fn a_source_that_is_not_asked_any_more_is_not_failing() {
        let (reach, now) = (Reach::new(), Instant::now());
        for _ in 0..IN_A_ROW {
            reach.note("a.example", Err(Failure::Timeout), now);
        }
        assert_eq!(reach.down(now + FORGOTTEN / 2), 1);
        assert_eq!(reach.down(now + FORGOTTEN), 0);
        // Its next trouble is a new one, and said again.
        let later = now + FORGOTTEN;
        let mut lines =
            (0..IN_A_ROW).map(|_| reach.note("a.example", Err(Failure::Timeout), later));
        assert!(lines.any(|line| line.is_some()));
    }

    #[tokio::test]
    async fn an_error_is_said_without_its_address() {
        let client = reqwest::Client::new();
        let request = client.get("http://127.0.0.1:1/?securityToken=hidden");
        let error = request.send().await.unwrap_err();
        assert!(error.to_string().contains("hidden"));
        assert_eq!(Failure::of(&error).to_string(), "no connection");
    }
}
