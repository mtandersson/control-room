//! Owner-only inspection. Neither endpoint contacts providers or schedules reads.
use super::net::{Local, metadata_allowed, uncached};
use crate::error::{ApiError, Body};
use crate::{rights::private_live::can_cache_live, store::Store};
use axum::{
    Router,
    extract::State,
    response::Response,
    routing::{get, post},
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::{AssertSqlSafe, QueryBuilder, Row, Sqlite};
use std::cmp::Ordering;

pub(super) fn router(store: Store) -> Router {
    Router::new()
        .route("/api/v1/live/data", get(catalog).post(page))
        .route("/api/v1/live/data/chart", post(chart))
        .route("/api/v1/live/data/history", post(history))
        .with_state(store)
}

fn check_rights() -> Result<(), ApiError> {
    can_cache_live().then_some(()).ok_or(ApiError::NO_RIGHTS)
}
/// A stored series: a measure in an area, from one source and in one unit.
#[derive(Serialize)]
#[cfg_attr(test, derive(utoipa::ToSchema))]
#[cfg_attr(test, schema(as = StoredSeries))]
pub(super) struct Series {
    /// Names the series in the other requests. It can differ in another
    /// database.
    id: i64,
    /// What is measured, such as `physical_flow`, `load`, `generation` or
    /// `day_ahead_price`.
    measure: String,
    /// `zone`, `border`, `country` or `currency`.
    area_kind: String,
    /// The area. For a border the zone that positive flow leaves.
    area: String,
    /// For a border the zone that positive flow enters, otherwise an empty
    /// text.
    to_area: String,
    /// Type of production or measure of capacity, otherwise an empty text.
    variant: String,
    /// Provider that the values are from.
    source: String,
    /// Unit of the values, such as `MW`, `GWh`, `EUR/MWh` or `EUR/GBP`.
    unit: String,
    /// Latest recorded exchange-rate interval start, in Unix seconds (UTC).
    /// Omitted for other measures or when no verified recorded rate exists.
    #[serde(skip_serializing_if = "Option::is_none")]
    latest_start_s: Option<i64>,
}
/// Series, start, end, value, whether it is estimated and when it was stored.
/// The times are Unix seconds. The last three are null where nothing is stored.
#[derive(Serialize)]
struct Observation(i64, i64, i64, Option<f64>, Option<i64>, Option<i64>);

#[cfg(test)]
impl utoipa::PartialSchema for Observation {
    fn schema() -> utoipa::openapi::RefOr<utoipa::openapi::schema::Schema> {
        use utoipa::openapi::schema::{ArrayBuilder, ArrayItems, ObjectBuilder, Schema, Type};
        let integer = || ObjectBuilder::new().schema_type(Type::Integer).build();
        let nullable_integer = || {
            ObjectBuilder::new()
                .schema_type(utoipa::openapi::schema::SchemaType::Array(vec![
                    Type::Integer,
                    Type::Null,
                ]))
                .build()
        };
        let nullable_number = ObjectBuilder::new()
            .schema_type(utoipa::openapi::schema::SchemaType::Array(vec![
                Type::Number,
                Type::Null,
            ]))
            .build();
        ArrayBuilder::new()
            .description(Some("A stored value, as six items: the series' `id`, start and end in Unix seconds, the value in the unit of the series, 1 if it is estimated and otherwise 0, and when it was stored in Unix seconds. The last three are null for a time without a value; zero is a value."))
            .prefix_items::<_, Schema>([integer().into(), integer().into(), integer().into(), nullable_number.into(), nullable_integer().into(), nullable_integer().into()])
            .items(ArrayItems::False)
            .min_items(Some(6))
            .max_items(Some(6))
            .into()
    }
}
#[cfg(test)]
impl utoipa::ToSchema for Observation {}

/// Identity of a raw observation whose native Grid delivery interval is unverified.
#[derive(Serialize)]
#[cfg_attr(test, derive(utoipa::ToSchema))]
struct LegacyRow {
    /// ID of this stored series.
    series_id: i64,
    /// Beginning of the raw stored interval in Unix seconds.
    start_s: i64,
}

/// What is stored of the chosen series in a window of time.
#[derive(Serialize)]
#[cfg_attr(test, derive(utoipa::ToSchema))]
#[cfg_attr(test, schema(as = StoredSummary))]
pub(super) struct Summary {
    /// Seconds with a non-legacy value inside the window, summed over the series.
    covered: i64,
    /// Seconds of stored legacy Grid intervals, excluded from covered.
    legacy_unverified: Option<i64>,
    /// Native interval provenance for observations in points, keyed by series ID and start.
    legacy_rows: Option<Vec<LegacyRow>>,
    /// Stored values that touch the window.
    count: i64,
    /// The values, by series and then time. Empty when more than 8 series were
    /// asked for or `count` is over 5,000, as there are too many to draw.
    points: Vec<Observation>,
}
/// Some of the stored values in a window of time.
#[derive(Serialize)]
#[cfg_attr(test, derive(utoipa::ToSchema))]
#[cfg_attr(test, schema(as = StoredPage))]
pub(super) struct Page {
    /// At most 100, or 50,000 with `export` in a bounded window. Only
    /// bounded windows include spans without a value.
    rows: Vec<Observation>,
    /// Native interval provenance for observations in this page, keyed by series ID and start.
    legacy_rows: Option<Vec<LegacyRow>>,
    /// Where the next page begins: send it as `after`. Null on the last page.
    #[cfg_attr(test, schema(required = true))]
    next: Option<Cursor>,
}

/// List what is stored
///
/// Every series in the database, without its values. No source is contacted.
#[cfg_attr(test, utoipa::path(
    get,
    path = "/api/v1/live/data",
    operation_id = "getStoredSeries",
    responses(
        (status = 200, description = "Successful response", body = Vec<Series>, content_type = "application/json", headers(("Cache-Control" = String, description = "no-store"))),
        crate::error::responses::NoRights,
        crate::error::responses::Database,
    )
))]
async fn catalog(_: Local, State(store): State<Store>) -> Result<Response, ApiError> {
    check_rights()?;
    let rows = sqlx::query_as::<
        _,
        (
            i64,
            String,
            String,
            String,
            String,
            String,
            String,
            String,
            Option<i64>,
        ),
    >(
        "SELECT id,measure,area_kind,area,to_area,variant,source,unit,
         CASE WHEN measure='exchange_rate' AND area_kind='currency' THEN
           (SELECT start_s FROM observations WHERE series_id=series.id
              AND start_s<=unixepoch() AND estimated=0 AND grid_interval_unverified=0
            ORDER BY start_s DESC LIMIT 1) END
         FROM series ORDER BY measure,area,to_area,source,variant",
    )
    .fetch_all(store.reader_pool())
    .await;
    let series: Vec<_> = rows?
        .into_iter()
        .filter(|(_, measure, kind, area, to, _, source, _, _)| {
            metadata_allowed(measure, source, kind, area, to)
        })
        .map(
            |(id, measure, area_kind, area, to_area, variant, source, unit, latest_start_s)| {
                Series {
                    id,
                    measure,
                    area_kind,
                    area,
                    to_area,
                    variant,
                    source,
                    unit,
                    latest_start_s,
                }
            },
        )
        .collect();
    Ok(uncached(series))
}

/// Which series, and what time. A value that only partly falls in the window
/// counts.
#[derive(Deserialize)]
#[cfg_attr(test, derive(utoipa::ToSchema))]
#[cfg_attr(test, schema(as = StoredWindow))]
struct Window {
    /// 1 to 4096 series, by the `id` in `GET /api/v1/live/data`. One that does
    /// not exist is ignored.
    #[cfg_attr(test, schema(min_items = 1, max_items = 4096))]
    ids: Vec<i64>,
    /// The beginning of the window, in Unix seconds.
    from: i64,
    /// The end of the window, in Unix seconds, not included. At most 24 hours
    /// after `from`.
    to: i64,
}
impl Window {
    fn check(&self) -> Result<(), ApiError> {
        if self.ids.is_empty() || self.ids.len() > 4096 {
            return Err(ApiError::invalid("Choose 1 to 4096 series."));
        }
        // Validate order and both bounds before subtracting untrusted times.
        // The ordered endpoints are then non-negative and bounded, so the
        // difference cannot overflow even for malicious i64 inputs.
        let in_range = self.from >= 0
            && self.to <= 253402300799
            && self.from < self.to
            && self.to - self.from <= 86400;
        in_range
            .then_some(())
            .ok_or(ApiError::invalid("Choose a time span of at most 24 hours."))
    }
}
// Include an overlapping interval even if it started before this UTC day.
// Non-overlap means only one such predecessor can exist per series.
const READ:&str="
WITH selected AS (SELECT * FROM series WHERE id IN (SELECT value FROM json_each(?1))),
stored AS (
 SELECT o.* FROM selected s JOIN observations o ON o.series_id=s.id
 WHERE o.start_s>=coalesce((SELECT max(start_s) FROM observations WHERE series_id=s.id AND start_s<?2),?2)
 AND o.start_s<?3 AND o.end_s>?2
)";
/// Summarise stored values
///
/// How many values the chosen series have in a window of at most 24 hours, how
/// much of it they cover, and the values themselves if there are few enough to
/// draw. No source is contacted.
#[cfg_attr(test, utoipa::path(
    post,
    path = "/api/v1/live/data/chart",
    operation_id = "getStoredSummary",
    request_body(content = Window, description = "Which series, and what time."),
    responses(
        (status = 200, description = "Successful response", body = Summary, content_type = "application/json", headers(("Cache-Control" = String, description = "no-store"))),
        crate::error::responses::NoRights,
        crate::error::responses::Invalid,
        crate::error::responses::InvalidBody,
        crate::error::responses::Database,
    )
))]
async fn chart(
    _: Local,
    State(store): State<Store>,
    Body(w): Body<Window>,
) -> Result<Response, ApiError> {
    check_rights()?;
    w.check()?;
    Ok(uncached(summary(&store, &w).await?))
}
/// The same snapshot is used for authorization and subsequent observation
/// queries. A guessed denied ID is indistinguishable from an unknown ID.
async fn permitted_ids(
    conn: &mut sqlx::SqliteConnection,
    ids: &[i64],
) -> Result<String, sqlx::Error> {
    let rows = sqlx::query_as::<_, (i64, String, String, String, String, String)>(
        "SELECT id,measure,source,area_kind,area,to_area FROM series WHERE id IN (SELECT value FROM json_each(?))")
        .bind(json!(ids).to_string()).fetch_all(conn).await?;
    Ok(json!(
        rows.into_iter()
            .filter(|(_, measure, source, kind, area, to)| metadata_allowed(
                measure, source, kind, area, to
            ))
            .map(|row| row.0)
            .collect::<Vec<_>>()
    )
    .to_string())
}

async fn summary(store: &Store, w: &Window) -> Result<Summary, sqlx::Error> {
    let mut tx = store.reader_pool().begin().await?;
    let ids = permitted_ids(&mut tx, &w.ids).await?;
    let (covered, legacy_unverified, count): (i64, i64, i64) = sqlx::query_as(AssertSqlSafe(format!(
        "{READ}
    SELECT coalesce(sum(CASE WHEN grid_interval_unverified=0 THEN min(end_s,?3)-max(start_s,?2) ELSE 0 END),0),coalesce(sum(CASE WHEN grid_interval_unverified=1 THEN min(end_s,?3)-max(start_s,?2) ELSE 0 END),0),count(*) FROM stored"
    )))
    .bind(&ids)
    .bind(w.from)
    .bind(w.to)
    .fetch_one(&mut *tx)
    .await?;
    let points = if w.ids.len() <= 8 && count <= 5000 {
        sqlx::query_as::<_,(i64,i64,i64,f64,i64,i64,i64)>(AssertSqlSafe(format!("{READ}
        SELECT series_id,start_s,end_s,value,estimated,written_s,grid_interval_unverified FROM stored ORDER BY series_id,start_s")))
            .bind(ids).bind(w.from).bind(w.to).fetch_all(&mut *tx).await?
    } else {
        vec![]
    };
    let mut legacy_rows = Vec::new();
    let points = points
        .into_iter()
        .map(|(series, start, end, value, estimated, written, legacy)| {
            if legacy == 1 {
                legacy_rows.push(LegacyRow {
                    series_id: series,
                    start_s: start,
                });
            }
            Observation(
                series,
                start,
                end,
                Some(value),
                Some(estimated),
                Some(written),
            )
        })
        .collect();
    Ok(Summary {
        covered,
        legacy_unverified: Some(legacy_unverified),
        legacy_rows: Some(legacy_rows),
        count,
        points,
    })
}

/// What the rows are ordered by. Ties are in series and time order.
///
/// - `start`: when the value begins to apply.
/// - `area`: the area, or both zones of a border.
/// - `source`: the provider.
/// - `variant`: type of production or measure of capacity.
/// - `value`: raw numeric value in the unit of its series.
/// - `unit`: the unit of the series.
/// - `latest`: the latest recorded exchange-rate interval start, if any.
/// - `status`: `Estimated`, `Unverified legacy`, `Missing` or `Recorded`.
/// - `written`: when the value was stored.
#[derive(Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[cfg_attr(test, derive(utoipa::ToSchema))]
#[cfg_attr(test, schema(as = StoredSort))]
#[serde(rename_all = "snake_case")]
enum Sort {
    #[default]
    Start,
    Area,
    Source,
    Variant,
    Value,
    Unit,
    Status,
    Written,
    Latest,
}
impl Sort {
    fn column(&self) -> &'static str {
        match self {
            Self::Start => "start_s",
            Self::Area => "place",
            Self::Source => "source",
            Self::Variant => "variant",
            Self::Value => "value",
            Self::Unit => "unit",
            Self::Latest => "latest_start_s",
            Self::Status => "status",
            Self::Written => "written_s",
        }
    }
}
/// A cursor keeps JSON scalar wire values without conflating a mismatched
/// sort key with SQL NULL. Invalid JSON shapes survive body decoding only
/// so the cursor validation can return the same typed HTTP 400 as other
/// invalid sort keys (rather than an extractor's HTTP 422).
#[derive(Deserialize, Serialize)]
#[serde(untagged)]
enum CursorKey {
    Integer(i64),
    Number(f64),
    Text(String),
    Null,
    #[serde(skip_serializing)]
    Invalid(serde::de::IgnoredAny),
}

/// A validated bind parameter. None is only a real nullable cursor key or
/// the absence of a cursor, never a type mismatch.
enum BoundKey<'a> {
    Integer(Option<i64>),
    Number(Option<f64>),
    Text(Option<&'a str>),
}
impl Sort {
    fn bind_key<'a>(&self, cursor: Option<&'a Cursor>) -> Result<BoundKey<'a>, ApiError> {
        use BoundKey::{Integer, Number, Text};
        use CursorKey as K;
        match (self, cursor.map(|c| &c.key)) {
            (Self::Start | Self::Written | Self::Latest, None)
            | (Self::Written | Self::Latest, Some(K::Null)) => Ok(Integer(None)),
            (Self::Start | Self::Written | Self::Latest, Some(K::Integer(value))) => {
                Ok(Integer(Some(*value)))
            }
            (Self::Value, None | Some(K::Null)) => Ok(Number(None)),
            (Self::Value, Some(K::Integer(value))) => Ok(Number(Some(*value as f64))),
            (Self::Value, Some(K::Number(value))) if value.is_finite() => Ok(Number(Some(*value))),
            (Self::Area | Self::Source | Self::Variant | Self::Unit | Self::Status, None) => {
                Ok(Text(None))
            }
            (
                Self::Area | Self::Source | Self::Variant | Self::Unit | Self::Status,
                Some(K::Text(value)),
            ) => Ok(Text(Some(value))),
            _ => Err(ApiError::invalid(
                "The pagination cursor key does not match the selected sort.",
            )),
        }
    }
}

/// The last row of a page, which the next one continues after.
#[derive(Deserialize, Serialize)]
#[cfg_attr(test, derive(utoipa::ToSchema))]
struct Cursor {
    #[cfg_attr(test, schema(schema_with = super::api::cursor_key))]
    key: CursorKey,
    /// Series of the last row.
    series_id: i64,
    /// Beginning of the last row, in Unix seconds.
    start_s: i64,
}
/// A window, and how to filter and order what is in it.
#[derive(Deserialize)]
#[cfg_attr(test, derive(utoipa::ToSchema))]
#[cfg_attr(test, schema(as = StoredRequest))]
struct Request {
    #[serde(flatten)]
    window: Window,
    /// What to order the rows by. Rows that have no such value come last.
    sort: Sort,
    /// Largest or latest first.
    desc: bool,
    /// Up to 50,000 rows in one page instead of 100.
    #[serde(default)]
    export: bool,
    /// `next` from the page before, asked for with the same filters and order.
    /// Null or omitted gives the first page.
    after: Option<Cursor>,
    /// Only rows that are `Recorded`, `Estimated`, `Unverified legacy` or `Missing`. Null or omitted
    /// gives all.
    status: Option<String>,
    /// Only values of at least this, in the unit of the series. Leaves out
    /// missing ones. Null or omitted is no limit.
    min: Option<f64>,
    /// Only values of at most this, in the unit of the series. Leaves out
    /// missing ones. Null or omitted is no limit.
    max: Option<f64>,
    /// Only rows with this text in the area, source, variant or value, in any
    /// case. At most 512 bytes. Null or omitted gives all.
    search: Option<String>,
}
/// Read stored values page by page
///
/// The chosen series in a window of at most 24 hours, filtered and in order.
/// Time without a value has rows of its own with the status `Missing`. It is a
/// POST as the list of series can be long; nothing is changed, and no source is
/// contacted.
#[cfg_attr(test, utoipa::path(
    post,
    path = "/api/v1/live/data",
    operation_id = "getStoredPage",
    request_body(content = Request, description = "Which values, and in what order."),
    responses(
        (status = 200, description = "Successful response", body = Page, content_type = "application/json", headers(("Cache-Control" = String, description = "no-store"))),
        crate::error::responses::NoRights,
        crate::error::responses::Invalid,
        crate::error::responses::InvalidBody,
        crate::error::responses::Database,
    )
))]
async fn page(
    _: Local,
    State(store): State<Store>,
    Body(q): Body<Request>,
) -> Result<Response, ApiError> {
    check_rights()?;
    q.window.check()?;
    if q.search.as_ref().is_some_and(|s| s.len() > 512) {
        return Err(ApiError::invalid("The search text is over 512 bytes."));
    }
    Ok(uncached(observations(&store, &q).await?))
}

/// Browse actual stored intervals across all dates, without inferred gaps.
#[derive(Deserialize)]
#[cfg_attr(test, derive(utoipa::ToSchema))]
#[cfg_attr(test, schema(as = StoredHistoryRequest))]
#[serde(deny_unknown_fields)]
struct HistoryRequest {
    /// 1 to 4096 series, using catalogue IDs. Unavailable IDs are ignored.
    #[cfg_attr(test, schema(min_items = 1, max_items = 4096))]
    ids: Vec<i64>,
    /// Sort column. Omitted retains the original chronological order.
    #[serde(default)]
    sort: Sort,
    /// Largest or latest first. Nulls last; ties by series ID and interval start.
    desc: bool,
    /// `next` from the last history page, with the same IDs and sort/direction.
    /// Null or omitted begins browsing.
    after: Option<Cursor>,
}
/// Browse all stored observation dates
///
/// At most 100 raw stored intervals. There are no synthetic gap rows, full
/// counts, coverage or all-history CSV exports. Sort any column; every row
/// has a stored value and write time, including estimated and legacy rows.
/// No source is contacted and no data is changed.
#[cfg_attr(test, utoipa::path(
    post,
    path = "/api/v1/live/data/history",
    operation_id = "getStoredHistory",
    request_body(content = HistoryRequest, description = "The chosen series, sort and pagination cursor."),
    responses(
        (status = 200, description = "Successful response", body = Page, content_type = "application/json", headers(("Cache-Control" = String, description = "no-store"))),
        crate::error::responses::NoRights,
        crate::error::responses::Invalid,
        crate::error::responses::InvalidBody,
        crate::error::responses::Database,
    )
))]
async fn history(
    _: Local,
    State(store): State<Store>,
    Body(q): Body<HistoryRequest>,
) -> Result<Response, ApiError> {
    check_rights()?;
    if !(1..=4096).contains(&q.ids.len()) {
        return Err(ApiError::invalid("Choose 1 to 4096 series."));
    }
    q.validate_cursor()?;
    Ok(uncached(history_page(&store, &q).await?))
}

const PAGE_CANDIDATES: usize = 101;
type HistoryRow = (i64, i64, i64, f64, i64, i64, i64);
// Numeric quality ranks preserve the same alphabetical order as bounded-day
// labels, with no synthetic Missing rows in all-date browsing. The exact
// expression is also the expression index in migration 0007.
const QUALITY_RANK: &str =
    "CASE WHEN grid_interval_unverified=1 THEN 3 WHEN estimated=0 THEN 2 ELSE 0 END";
const LATEST_RATE: &str = "CASE WHEN measure='exchange_rate' AND area_kind='currency' THEN
   (SELECT start_s FROM observations WHERE series_id=series.id
      AND start_s<=unixepoch() AND estimated=0 AND grid_interval_unverified=0
    ORDER BY start_s DESC LIMIT 1) END";
const HISTORY_COLUMNS: &str =
    "series_id,start_s,end_s,value,estimated,written_s,grid_interval_unverified";

fn quality_rank(label: &str) -> Option<i64> {
    match label {
        "Estimated" => Some(0),
        "Recorded" => Some(2),
        "Unverified legacy" => Some(3),
        _ => None,
    }
}
fn quality_label(rank: i64) -> &'static str {
    match rank {
        0 => "Estimated",
        2 => "Recorded",
        _ => "Unverified legacy",
    }
}
impl HistoryRequest {
    fn validate_cursor(&self) -> Result<(), ApiError> {
        self.sort.bind_key(self.after.as_ref())?;
        let Some(after) = &self.after else {
            return Ok(());
        };
        let valid = (0..=253402300799).contains(&after.start_s)
            && match (&self.sort, &after.key) {
                (Sort::Start, CursorKey::Integer(key)) => *key == after.start_s,
                (Sort::Value | Sort::Written, CursorKey::Null) => false,
                (Sort::Status, CursorKey::Text(label)) => quality_rank(label).is_some(),
                _ => true,
            };
        valid.then_some(()).ok_or(ApiError::invalid(
            "The history cursor key does not match the selected sort.",
        ))
    }
    fn direction(&self) -> (&'static str, &'static str) {
        if self.desc {
            ("DESC", "<")
        } else {
            ("ASC", ">")
        }
    }
}
impl Sort {
    /// A key shared by every row of one metadata series, or None for an
    /// observation-specific key that needs an indexed seek.
    fn metadata_expression(self) -> Option<&'static str> {
        match self {
            Self::Area => Some("area||CASE WHEN to_area='' THEN '' ELSE ' → '||to_area END"),
            Self::Source => Some("source"),
            Self::Variant => Some("variant"),
            Self::Unit => Some("unit"),
            Self::Latest => Some(LATEST_RATE),
            _ => None,
        }
    }
    fn observation_expression(self) -> &'static str {
        match self {
            Self::Start => "start_s",
            Self::Value => "value",
            Self::Written => "written_s",
            Self::Status => QUALITY_RANK,
            _ => unreachable!("metadata sort"),
        }
    }
    fn history_row_key(self, r: &HistoryRow) -> CursorKey {
        match self {
            Self::Start => CursorKey::Integer(r.1),
            Self::Value => CursorKey::Number(r.3),
            Self::Written => CursorKey::Integer(r.5),
            Self::Status => CursorKey::Text(
                quality_label(if r.6 == 1 {
                    3
                } else if r.4 == 0 {
                    2
                } else {
                    0
                })
                .into(),
            ),
            _ => unreachable!("metadata sort"),
        }
    }
    fn read_history_key(
        self,
        r: &sqlx::sqlite::SqliteRow,
        col: usize,
    ) -> Result<CursorKey, sqlx::Error> {
        Ok(match self {
            Self::Start | Self::Written | Self::Latest => r
                .try_get::<Option<i64>, _>(col)?
                .map_or(CursorKey::Null, CursorKey::Integer),
            Self::Value => CursorKey::Number(r.try_get::<f64, _>(col)?),
            Self::Status => CursorKey::Text(quality_label(r.try_get::<i64, _>(col)?).into()),
            _ => CursorKey::Text(r.try_get::<String, _>(col)?),
        })
    }
    fn push_history_key(self, sql: &mut QueryBuilder<Sqlite>, key: &CursorKey) {
        match (self, key) {
            (Self::Value, CursorKey::Integer(i)) => {
                sql.push_bind(*i as f64);
            }
            (_, CursorKey::Integer(i)) => {
                sql.push_bind(*i);
            }
            (_, CursorKey::Number(n)) => {
                sql.push_bind(*n);
            }
            (Self::Status, CursorKey::Text(label)) => {
                sql.push_bind(quality_rank(label).expect("validated quality rank"));
            }
            (_, CursorKey::Text(s)) => {
                sql.push_bind(s.clone());
            }
            (_, CursorKey::Null) => {
                sql.push_bind(Option::<i64>::None);
            }
            (_, CursorKey::Invalid(_)) => unreachable!("validated cursor"),
        }
    }
}
fn history_key_cmp(a: &CursorKey, b: &CursorKey, desc: bool) -> Ordering {
    // SQLite treats -0 and 0 as equal. Null remains last in either direction.
    let order = match (a, b) {
        (CursorKey::Null, CursorKey::Null) => return Ordering::Equal,
        (CursorKey::Null, _) => return Ordering::Greater,
        (_, CursorKey::Null) => return Ordering::Less,
        (CursorKey::Integer(a), CursorKey::Integer(b)) => a.cmp(b),
        (CursorKey::Number(a), CursorKey::Number(b)) => {
            a.partial_cmp(b).expect("finite SQLite value")
        }
        (CursorKey::Integer(a), CursorKey::Number(b)) => {
            (*a as f64).partial_cmp(b).expect("finite cursor")
        }
        (CursorKey::Number(a), CursorKey::Integer(b)) => {
            a.partial_cmp(&(*b as f64)).expect("finite cursor")
        }
        (CursorKey::Text(a), CursorKey::Text(b)) => a.cmp(b),
        _ => unreachable!("matching sort types"),
    };
    if desc { order.reverse() } else { order }
}

/// Metadata keys order whole series; only seek their primary-key rows in
/// (series,start) order until the page is full. The catalogue itself is small.
async fn history_metadata(
    conn: &mut sqlx::SqliteConnection,
    ids: String,
    q: &HistoryRequest,
    expression: &str,
) -> Result<Vec<(HistoryRow, CursorKey)>, sqlx::Error> {
    let (dir, op) = q.direction();
    let mut sql = QueryBuilder::<Sqlite>::new(format!(
        "WITH selected AS MATERIALIZED (SELECT id,{expression} AS key FROM series WHERE id IN (SELECT value FROM json_each("
    ));
    sql.push_bind(ids).push("))) SELECT id,key FROM selected");
    if let Some(after) = &q.after {
        sql.push(" WHERE (key IS NULL AND ");
        q.sort.push_history_key(&mut sql, &after.key);
        sql.push(format!(" IS NOT NULL) OR key {op} "));
        q.sort.push_history_key(&mut sql, &after.key);
        sql.push(" OR (key IS ");
        q.sort.push_history_key(&mut sql, &after.key);
        sql.push(" AND id>=").push_bind(after.series_id).push(")");
    }
    sql.push(format!(" ORDER BY key {dir} NULLS LAST,id"));
    let series = sql.build().fetch_all(&mut *conn).await?;
    let mut result = Vec::new();
    for s in series {
        let id: i64 = s.try_get(0)?;
        let key = q.sort.read_history_key(&s, 1)?;
        let mut read = QueryBuilder::<Sqlite>::new(format!(
            "SELECT {HISTORY_COLUMNS} FROM observations WHERE series_id="
        ));
        read.push_bind(id);
        if let Some(after) = &q.after
            && after.series_id == id
            && history_key_cmp(&key, &after.key, false) == Ordering::Equal
        {
            read.push(" AND start_s>").push_bind(after.start_s);
        }
        read.push(" ORDER BY start_s LIMIT ")
            .push_bind((PAGE_CANDIDATES - result.len()) as i64);
        let rows = read
            .build_query_as::<HistoryRow>()
            .fetch_all(&mut *conn)
            .await?;
        for row in rows {
            // Decode from the same authorized catalogue snapshot. Key is
            // duplicated only for the at-most-101 page candidates.
            result.push((row, q.sort.read_history_key(&s, 1)?));
        }
        if result.len() >= PAGE_CANDIDATES {
            break;
        }
    }
    Ok(result)
}

/// Seek the first eligible key in each series. Only the first 101 heads
/// matter: each of the earlier heads supplies at least one candidate row.
async fn history_heads(
    conn: &mut sqlx::SqliteConnection,
    ids: String,
    q: &HistoryRequest,
    key: &str,
) -> Result<Vec<sqlx::sqlite::SqliteRow>, sqlx::Error> {
    let (dir, op) = q.direction();
    let mut sql = QueryBuilder::<Sqlite>::new("WITH heads AS MATERIALIZED (SELECT id,");
    if let Some(after) = &q.after {
        // For all keys ties are id/start ASC, regardless of key direction.
        // The equal-key probe seeks directly to the permitted tie suffix.
        sql.push(format!(
            "coalesce((SELECT {key} FROM observations WHERE series_id=series.id AND series.id>="
        ));
        sql.push_bind(after.series_id).push(format!(" AND {key}="));
        q.sort.push_history_key(&mut sql, &after.key);
        sql.push(" AND start_s>CASE WHEN series.id=")
            .push_bind(after.series_id)
            .push(" THEN ")
            .push_bind(after.start_s)
            .push(" ELSE ")
            .push_bind(i64::MIN)
            .push(" END LIMIT 1),");
    }
    sql.push(format!(
        "(SELECT {key} FROM observations WHERE series_id=series.id"
    ));
    if let Some(after) = &q.after {
        sql.push(format!(" AND {key} {op} "));
        q.sort.push_history_key(&mut sql, &after.key);
    }
    sql.push(format!(" ORDER BY {key} {dir} LIMIT 1)"));
    if q.after.is_some() {
        sql.push(")");
    }
    sql.push(" AS head FROM series WHERE id IN (SELECT value FROM json_each(").push_bind(ids)
        .push(format!("))) SELECT id,head FROM heads WHERE head IS NOT NULL ORDER BY head {dir},id LIMIT {PAGE_CANDIDATES}"));
    sql.build().fetch_all(conn).await
}

async fn history_group(
    conn: &mut sqlx::SqliteConnection,
    sort: Sort,
    id: i64,
    key: &str,
    value: &CursorKey,
    after_start: Option<i64>,
    limit: usize,
) -> Result<Vec<HistoryRow>, sqlx::Error> {
    let mut sql = QueryBuilder::<Sqlite>::new(format!(
        "SELECT {HISTORY_COLUMNS} FROM observations WHERE series_id="
    ));
    sql.push_bind(id).push(format!(" AND {key}="));
    sort.push_history_key(&mut sql, value);
    if let Some(start) = after_start {
        sql.push(" AND start_s>").push_bind(start);
    }
    sql.push(" ORDER BY start_s LIMIT ").push_bind(limit as i64);
    sql.build_query_as().fetch_all(conn).await
}

async fn history_candidates(
    conn: &mut sqlx::SqliteConnection,
    q: &HistoryRequest,
    id: i64,
    head: &CursorKey,
    key: &str,
) -> Result<Vec<HistoryRow>, sqlx::Error> {
    let (dir, op) = q.direction();
    if q.sort == Sort::Start {
        let inclusive = if q.desc { "<=" } else { ">=" };
        let mut sql = QueryBuilder::<Sqlite>::new(format!(
            "SELECT {HISTORY_COLUMNS} FROM observations WHERE series_id="
        ));
        sql.push_bind(id).push(format!(" AND start_s {inclusive} "));
        q.sort.push_history_key(&mut sql, head);
        sql.push(format!(" ORDER BY start_s {dir} LIMIT {PAGE_CANDIDATES}"));
        return sql.build_query_as().fetch_all(conn).await;
    }
    let after_start = q
        .after
        .as_ref()
        .filter(|a| a.series_id == id && history_key_cmp(head, &a.key, false) == Ordering::Equal)
        .map(|a| a.start_s);
    // First group in ASC start order (including a possibly partial cursor tie).
    let mut rows = history_group(conn, q.sort, id, key, head, after_start, PAGE_CANDIDATES).await?;
    let remaining = PAGE_CANDIDATES - rows.len();
    if remaining == 0 {
        return Ok(rows);
    }
    // Same-direction key/start lets SQLite use the single composite index in
    // either direction without sorting an arbitrarily large repeated value.
    let mut sql = QueryBuilder::<Sqlite>::new(format!(
        "SELECT {HISTORY_COLUMNS} FROM observations WHERE series_id="
    ));
    sql.push_bind(id).push(format!(" AND {key} {op} "));
    q.sort.push_history_key(&mut sql, head);
    sql.push(format!(" ORDER BY {key} {dir},start_s {dir} LIMIT "))
        .push_bind(remaining as i64);
    let mut tail: Vec<HistoryRow> = sql.build_query_as().fetch_all(&mut *conn).await?;
    if q.desc && tail.len() == remaining {
        // Every earlier group was retrieved in full. Only the final group's
        // cut may be arbitrary; replace it with its first ASC-start suffix.
        // This is a bounded indexed seek even when millions have equal keys.
        let boundary = q.sort.history_row_key(tail.last().unwrap());
        let count = tail
            .iter()
            .rev()
            .take_while(|r| {
                history_key_cmp(&q.sort.history_row_key(r), &boundary, false) == Ordering::Equal
            })
            .count();
        tail.truncate(tail.len() - count);
        tail.extend(history_group(conn, q.sort, id, key, &boundary, None, count).await?);
    }
    rows.extend(tail);
    Ok(rows)
}

fn compare_history(
    a: &(HistoryRow, CursorKey),
    b: &(HistoryRow, CursorKey),
    desc: bool,
) -> Ordering {
    history_key_cmp(&a.1, &b.1, desc).then_with(|| (a.0.0, a.0.1).cmp(&(b.0.0, b.0.1)))
}

async fn history_page(store: &Store, q: &HistoryRequest) -> Result<Page, sqlx::Error> {
    let mut tx = store.reader_pool().begin().await?;
    let ids = permitted_ids(&mut tx, &q.ids).await?;
    let mut rows = if let Some(expression) = q.sort.metadata_expression() {
        history_metadata(&mut tx, ids, q, expression).await?
    } else {
        let key = q.sort.observation_expression();
        let heads = history_heads(&mut tx, ids, q, key).await?;
        let mut rows: Vec<(HistoryRow, CursorKey)> = Vec::with_capacity(2 * PAGE_CANDIDATES);
        for h in heads {
            let id: i64 = h.try_get(0)?;
            let head = q.sort.read_history_key(&h, 1)?;
            // Heads are already sorted. Once this head cannot precede the
            // current last candidate, no later series can contribute. In
            // particular a large common status/value group needs only one
            // series page, not 101 equal-key pages.
            if rows.len() == PAGE_CANDIDATES
                && let Some((last, last_key)) = rows.last()
                && history_key_cmp(&head, last_key, q.desc).then_with(|| id.cmp(&last.0))
                    == Ordering::Greater
            {
                break;
            }
            rows.extend(
                history_candidates(&mut tx, q, id, &head, key)
                    .await?
                    .into_iter()
                    .map(|r| {
                        let key = q.sort.history_row_key(&r);
                        (r, key)
                    }),
            );
            rows.sort_unstable_by(|a, b| compare_history(a, b, q.desc));
            rows.truncate(PAGE_CANDIDATES);
        }
        rows
    };
    rows.sort_unstable_by(|a, b| compare_history(a, b, q.desc));
    let more = rows.len() >= PAGE_CANDIDATES;
    rows.truncate(PAGE_CANDIDATES - 1);
    let next = if more {
        let (r, key) = rows.last().expect("full page");
        Some(Cursor {
            key: match key {
                CursorKey::Integer(i) => CursorKey::Integer(*i),
                CursorKey::Number(n) => CursorKey::Number(*n),
                CursorKey::Text(s) => CursorKey::Text(s.clone()),
                CursorKey::Null => CursorKey::Null,
                CursorKey::Invalid(_) => unreachable!("stored key"),
            },
            series_id: r.0,
            start_s: r.1,
        })
    } else {
        None
    };
    let mut legacy_rows = Vec::new();
    let rows = rows
        .into_iter()
        .map(|((id, start, end, value, estimated, written, legacy), _)| {
            if legacy == 1 {
                legacy_rows.push(LegacyRow {
                    series_id: id,
                    start_s: start,
                });
            }
            Observation(id, start, end, Some(value), Some(estimated), Some(written))
        })
        .collect();
    Ok(Page {
        rows,
        legacy_rows: Some(legacy_rows),
        next,
    })
}

// The sentinel closes the last gap, including a completely empty window.
// Only gap boundaries are clipped. Stored observations retain their raw times.
const INTERVALS:&str=",
edges AS (
 SELECT series_id,start_s,end_s FROM stored
 UNION ALL SELECT id,?3,?3 FROM selected
), gaps AS (
 SELECT series_id,lag(end_s,1,?2) OVER(PARTITION BY series_id ORDER BY start_s) AS lo,start_s AS hi FROM edges
), spans(series_id,start_s,end_s,value,estimated,written_s,grid_interval_unverified) AS (
 SELECT series_id,start_s,end_s,value,estimated,written_s,grid_interval_unverified FROM stored
 UNION ALL SELECT series_id,lo,hi,NULL,NULL,NULL,NULL FROM gaps WHERE lo<hi
), labeled AS (
 SELECT spans.*,area||CASE WHEN to_area='' THEN '' ELSE ' → '||to_area END AS place,source,variant,unit,
 CASE WHEN grid_interval_unverified=1 THEN 'Unverified legacy' WHEN estimated=0 THEN 'Recorded' WHEN estimated=1 THEN 'Estimated' ELSE 'Missing' END AS status,
 CASE WHEN measure='exchange_rate' AND area_kind='currency' THEN
   (SELECT start_s FROM observations WHERE series_id=selected.id
      AND start_s<=unixepoch() AND estimated=0 AND grid_interval_unverified=0
    ORDER BY start_s DESC LIMIT 1) END AS latest_start_s
 FROM spans JOIN selected ON selected.id=series_id
)";
async fn observations(store: &Store, q: &Request) -> Result<Page, ApiError> {
    let cursor = q.sort.bind_key(q.after.as_ref())?;
    // Only fixed SQL fragments enter the statement. Ties use the real composite
    // primary key, including for descending order. Null keys always come last.
    let limit: usize = if q.export { 50_000 } else { 100 };
    let key = q.sort.column();
    let (dir, op) = if q.desc { ("DESC", "<") } else { ("ASC", ">") };
    let sql=format!("{READ}{INTERVALS}
    SELECT series_id,start_s,end_s,value,estimated,written_s,grid_interval_unverified,{key} AS sort_key FROM labeled
    WHERE (?4 IS NULL OR status=?4) AND (?5 IS NULL OR value>=?5) AND (?6 IS NULL OR value<=?6)
    AND (?7='' OR instr(lower(place||' '||source||' '||variant||' '||coalesce(value,'')),lower(?7))>0)
    AND (?8 IS NULL OR ({key} IS NULL AND ?9 IS NOT NULL) OR {key} {op} ?9
         OR ({key} IS ?9 AND (series_id,start_s)>(?8,?10)))
    ORDER BY {key} {dir} NULLS LAST,series_id,start_s LIMIT ?11");
    let w = &q.window;
    let after = q.after.as_ref();
    let mut tx = store.reader_pool().begin().await?;
    let ids = permitted_ids(&mut tx, &w.ids).await?;
    let query = sqlx::query(AssertSqlSafe(sql))
        .bind(ids)
        .bind(w.from)
        .bind(w.to)
        .bind(q.status.as_deref())
        .bind(q.min)
        .bind(q.max)
        .bind(q.search.as_deref().unwrap_or(""))
        .bind(after.map(|c| c.series_id));
    let query = match cursor {
        BoundKey::Integer(value) => query.bind(value),
        BoundKey::Number(value) => query.bind(value),
        BoundKey::Text(value) => query.bind(value),
    };
    let rows = query
        .bind(after.map(|c| c.start_s))
        .bind((limit + 1) as i64)
        .fetch_all(&mut *tx)
        .await?;
    let mut items = Vec::new();
    let mut legacy_rows = Vec::new();
    let mut next = None;
    for r in rows.iter().take(limit) {
        let series_id = r.try_get::<i64, _>(0)?;
        let start_s = r.try_get::<i64, _>(1)?;
        if r.try_get::<Option<i64>, _>(6)? == Some(1) {
            legacy_rows.push(LegacyRow { series_id, start_s });
        }
        items.push(Observation(
            series_id,
            start_s,
            r.try_get::<i64, _>(2)?,
            r.try_get::<Option<f64>, _>(3)?,
            r.try_get::<Option<i64>, _>(4)?,
            r.try_get::<Option<i64>, _>(5)?,
        ));
        if items.len() == limit && rows.len() > limit {
            let key = match q.sort {
                Sort::Start | Sort::Written | Sort::Latest => r
                    .try_get::<Option<i64>, _>(7)?
                    .map_or(CursorKey::Null, CursorKey::Integer),
                Sort::Value => r
                    .try_get::<Option<f64>, _>(7)?
                    .map_or(CursorKey::Null, CursorKey::Number),
                _ => CursorKey::Text(r.try_get::<String, _>(7)?),
            };
            next = Some(Cursor {
                key,
                series_id,
                start_s,
            });
        }
    }
    Ok(Page {
        rows: items,
        legacy_rows: Some(legacy_rows),
        next,
    })
}

#[cfg(test)]
pub(super) fn openapi() -> utoipa::openapi::OpenApi {
    #[derive(utoipa::OpenApi)]
    #[openapi(paths(catalog, page, chart, history))]
    struct Api;
    <Api as utoipa::OpenApi>::openapi()
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::{StatusCode, header};
    use axum::{body::Body, http::Request as Http};
    use serde_json::Value;
    use tower::ServiceExt;
    // As the page gets them.
    async fn summary(store: &Store, w: &Window) -> Result<Value, sqlx::Error> {
        let summary = super::summary(store, w).await?;
        Ok(serde_json::to_value(summary).unwrap())
    }
    async fn observations(store: &Store, q: &Request) -> Result<Value, ApiError> {
        let page = super::observations(store, q).await?;
        Ok(serde_json::to_value(page).unwrap())
    }
    async fn fixture() -> Store {
        let store = Store::in_memory().await.unwrap();
        sqlx::raw_sql("INSERT INTO series VALUES(1,'physical_flow','border','SE3','SE4','','svk','MW'),(2,'physical_flow','border','SE3','SE4','','entsoe','MW');
 WITH RECURSIVE n(i) AS (VALUES(0) UNION ALL SELECT i+1 FROM n WHERE i<101)
 INSERT INTO observations(series_id,start_s,end_s,value,estimated,written_s) SELECT 1,i*60,i*60+60,CASE i WHEN 0 THEN -2.0 ELSE 0.0 END,0,123 FROM n;
 INSERT INTO observations(series_id,start_s,end_s,value,estimated,written_s) VALUES(2,120,180,4.0,1,124);").execute(store.reader_pool()).await.unwrap();
        store
    }
    #[tokio::test]
    async fn rate_catalogue_reports_latest_recorded_date_without_creating_observations() {
        let store = fixture().await;
        sqlx::raw_sql("INSERT INTO series VALUES(3,'exchange_rate','currency','SEK','','','ecb','SEK/EUR'),(4,'exchange_rate','currency','GBP','','','ecb','EUR/GBP'),(5,'exchange_rate','currency','ISK','','','ecb','EUR/ISK'),(6,'exchange_rate','currency','OTHER','','','unknown','SEK/EUR');
            INSERT INTO observations(series_id,start_s,end_s,value,estimated,written_s,grid_interval_unverified) VALUES
            (3,unixepoch('2024-12-28'),unixepoch('2024-12-29'),11.3,0,123,0),
            (3,unixepoch('2024-12-29'),unixepoch('2024-12-30'),11.4,0,124,0),
            (3,unixepoch('2024-12-30'),unixepoch('2024-12-31'),11.5,1,125,0),
            (3,unixepoch()+86400,unixepoch()+172800,999.0,0,126,0),
            (4,unixepoch('2024-12-29'),unixepoch('2024-12-30'),1.2,0,127,0),
            (5,unixepoch('2024-12-29'),unixepoch('2024-12-30'),0.01,0,128,1),
            (6,unixepoch('2024-12-29'),unixepoch('2024-12-30'),77.0,0,129,0);").execute(store.reader_pool()).await.unwrap();
        let res = router(store.clone())
            .oneshot(
                Http::builder()
                    .uri("/api/v1/live/data")
                    .header("host", "localhost")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        let body = axum::body::to_bytes(res.into_body(), usize::MAX)
            .await
            .unwrap();
        let catalogue: Vec<Value> = serde_json::from_slice(&body).unwrap();
        let get = |id| catalogue.iter().find(|row| row["id"] == id).unwrap();
        let expected = 1735430400; // 2024-12-29T00:00:00Z
        assert_eq!(get(3)["latest_start_s"], expected);
        assert_eq!(get(4)["latest_start_s"], expected);
        assert_eq!(get(3)["unit"], "SEK/EUR");
        assert_eq!(get(4)["unit"], "EUR/GBP");
        assert!(get(5).get("latest_start_s").is_none());
        assert!(get(1).get("latest_start_s").is_none());
        assert!(!catalogue.iter().any(|row| row["id"] == 6));
        let req: Request = serde_json::from_value(
            json!({"ids":[3,4],"from":expected,"to":expected+86400,"sort":"start","desc":false}),
        )
        .unwrap();
        let page = observations(&store, &req).await.unwrap();
        assert_eq!(
            page["rows"],
            json!([
                [3, expected, expected + 86400, 11.4, 0, 124],
                [4, expected, expected + 86400, 1.2, 0, 127]
            ])
        );
        let gap: Request = serde_json::from_value(
            json!({"ids":[3,4],"from":expected+3*86400,"to":expected+4*86400,"sort":"start","desc":false}),
        )
        .unwrap();
        let page = observations(&store, &gap).await.unwrap();
        assert!(
            page["rows"]
                .as_array()
                .unwrap()
                .iter()
                .all(|row| row[3].is_null())
        );
    }

    #[tokio::test]
    async fn denied_and_unknown_rows_never_leak_to_guessed_ids_or_export() {
        let store = fixture().await;
        sqlx::raw_sql("INSERT INTO series VALUES(3,'day_ahead_price','zone','MD','','','opem','MDL/MWh'),(4,'physical_flow','border','SE3','SE4','','unknown','MW'),(5,'day_ahead_price','zone','FR','','','elprisetjustnu','EUR/MWh'),(6,'physical_flow','border','SE3','SE4','','rebase-entsoe','MW'); INSERT INTO observations(series_id,start_s,end_s,value,estimated,written_s,grid_interval_unverified) VALUES(3,60,120,987654.0,0,123,1),(4,60,120,987655.0,0,123,0),(5,60,120,987656.0,0,123,0),(6,60,120,42.0,0,123,1);").execute(store.reader_pool()).await.unwrap();
        let app = router(store.clone());
        let res = app
            .clone()
            .oneshot(
                Http::builder()
                    .uri("/api/v1/live/data")
                    .header("host", "localhost")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        let body = axum::body::to_bytes(res.into_body(), usize::MAX)
            .await
            .unwrap();
        let catalog: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(catalog.as_array().unwrap().len(), 3);
        for export in [false, true] {
            let req: Request = serde_json::from_value(json!({"ids":[1,3,4,5,6],"from":60,"to":120,"sort":"start","desc":false,"export":export})).unwrap();
            let page = observations(&store, &req).await.unwrap();
            assert_eq!(
                page["rows"],
                json!([[1, 60, 120, 0.0, 0, 123], [6, 60, 120, 42.0, 0, 123]])
            );
            assert_eq!(page["legacy_rows"], json!([{"series_id":6,"start_s":60}]));
            let report = summary(&store, &req.window).await.unwrap();
            assert_eq!(report["count"], 2);
            assert_eq!(report["covered"], 60);
            assert_eq!(report["legacy_unverified"], 60);
            assert_eq!(report["legacy_rows"], json!([{"series_id":6,"start_s":60}]));
        }
        let count: i64 =
            sqlx::query_scalar("SELECT count(*) FROM observations WHERE series_id IN (3,4,5)")
                .fetch_one(store.reader_pool())
                .await
                .unwrap();
        assert_eq!(count, 3);
    }

    #[tokio::test]
    async fn fractional_cursor_round_trips_and_export_reads_one_snapshot() {
        let store = fixture().await;
        sqlx::query("UPDATE observations SET value=? WHERE series_id=1")
            .bind(26.799691685000006_f64)
            .execute(store.reader_pool())
            .await
            .unwrap();
        let mut req: Request = serde_json::from_value(
            json!({"ids":[1],"from":0,"to":6120,"sort":"value","desc":true}),
        )
        .unwrap();
        let first = observations(&store, &req).await.unwrap();
        req.after = serde_json::from_str(&first["next"].to_string()).unwrap();
        let second = observations(&store, &req).await.unwrap();
        assert_eq!(second["rows"][0][1], 6000);
        assert!(second["next"].is_null());
        req.after = None;
        req.export = true;
        let export = observations(&store, &req).await.unwrap();
        assert_eq!(export["rows"].as_array().unwrap().len(), 102);
    }
    #[tokio::test]
    async fn pages_with_ties_and_gaps() {
        let store = fixture().await;
        for sort in [
            "start", "area", "source", "variant", "value", "status", "written",
        ] {
            for desc in [false, true] {
                let mut req: Request = serde_json::from_value(
                    json!({"ids":[1,2],"from":30,"to":6300,"sort":sort,"desc":desc}),
                )
                .unwrap();
                let first = observations(&store, &req).await.unwrap();
                assert_eq!(first["rows"].as_array().unwrap().len(), 100);
                if sort == "value" {
                    assert_eq!(first["rows"][0][3], if desc { 4.0 } else { -2.0 });
                }
                req.after = serde_json::from_value(first["next"].clone()).unwrap();
                let second = observations(&store, &req).await.unwrap();
                assert!(second["next"].is_null());
                let rows: Vec<_> = first["rows"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .chain(second["rows"].as_array().unwrap())
                    .cloned()
                    .collect();
                let keys: std::collections::BTreeSet<_> = rows
                    .iter()
                    .map(|r| (r[0].as_i64().unwrap(), r[1].as_i64().unwrap()))
                    .collect();
                assert_eq!(keys.len(), 106);
                req.after = None;
                req.export = true;
                assert_eq!(
                    json!(rows),
                    observations(&store, &req).await.unwrap()["rows"]
                );
            }
        }
    }
    #[tokio::test]
    async fn history_every_sort_matches_bounded_actual_rows_across_tie_boundaries() {
        let store = fixture().await;
        sqlx::raw_sql("INSERT INTO series VALUES(3,'exchange_rate','currency','SEK','','','ecb','SEK/EUR'),(4,'physical_flow','border','SE3','SE4','other','svk','MW'),(5,'day_ahead_price','zone','FR','','','unknown','EUR/MWh');
        WITH RECURSIVE n(i) AS (VALUES(0) UNION ALL SELECT i+1 FROM n WHERE i<302)
        INSERT INTO observations(series_id,start_s,end_s,value,estimated,written_s,grid_interval_unverified)
        SELECT s.id,i*90,i*90+60,CASE i WHEN 0 THEN 100.125 WHEN 302 THEN -5.25 ELSE 0.0 END,
           CASE WHEN i%7=0 THEN 1 ELSE 0 END,CASE WHEN i=0 THEN 1000 ELSE 500 END,
           CASE WHEN i%9=0 THEN 1 ELSE 0 END FROM n,series s WHERE s.id IN(3,4,5);").execute(store.reader_pool()).await.unwrap();
        for sort in [
            "start", "area", "source", "variant", "value", "unit", "status", "written", "latest",
        ] {
            for desc in [false, true] {
                let expected: Request=serde_json::from_value(json!({"ids":[1,2,3,4,5,9876],"from":0,"to":30000,"sort":sort,"desc":desc,"export":true})).unwrap();
                let expected = observations(&store, &expected).await.unwrap()["rows"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .filter(|r| !r[3].is_null())
                    .cloned()
                    .collect::<Vec<_>>();
                let mut req: HistoryRequest =
                    serde_json::from_value(json!({"ids":[1,2,3,4,5,9876],"sort":sort,"desc":desc}))
                        .unwrap();
                let mut actual = Vec::new();
                loop {
                    req.validate_cursor().unwrap();
                    let page =
                        serde_json::to_value(history_page(&store, &req).await.unwrap()).unwrap();
                    let observed = page["rows"].as_array().unwrap();
                    assert!(observed.len() <= 100);
                    assert!(observed.iter().all(|r| r[0] != 5 && r[3].is_number()));
                    actual.extend(observed.iter().cloned());
                    assert!(
                        actual.len() <= expected.len(),
                        "{sort} {desc}: duplicate rows"
                    );
                    if page["next"].is_null() {
                        break;
                    }
                    assert!(!observed.is_empty());
                    req.after = serde_json::from_value(page["next"].clone()).unwrap();
                }
                assert_eq!(actual, expected, "{sort} {desc}");
            }
        }
    }

    #[tokio::test]
    async fn coverage_ignores_row_filters_and_clips_overlap() {
        let store = fixture().await;
        let mut req: Request = serde_json::from_value(
            json!({"ids":[1,2],"from":30,"to":240,"sort":"start","desc":false,"status":"Missing"}),
        )
        .unwrap();
        let result = summary(&store, &req.window).await.unwrap();
        assert_eq!(result["covered"], 270);
        assert_eq!(result["count"], 5);
        let gaps = observations(&store, &req).await.unwrap();
        assert_eq!(
            gaps["rows"],
            json!([
                [2, 30, 120, null, null, null],
                [2, 180, 240, null, null, null]
            ])
        );
        req.status = None;
        req.min = Some(0.0);
        req.max = Some(0.0);
        req.search = Some("se3".into());
        assert_eq!(
            observations(&store, &req).await.unwrap()["rows"]
                .as_array()
                .unwrap()
                .len(),
            3
        );
        req.search = Some("' OR 1=1 --".into());
        assert_eq!(observations(&store, &req).await.unwrap()["rows"], json!([]));
    }
    #[tokio::test]
    async fn both_http_endpoints_reject_extreme_windows_before_subtraction() {
        let app = router(fixture().await);
        const LAST_SECOND: i64 = 253402300799;
        let invalid = [
            // In release, these previously wrapped to a small positive span.
            (i64::MAX, i64::MIN),
            (i64::MAX, i64::MIN + 86399),
            (i64::MAX, 0),
            (0, i64::MAX),
            (i64::MIN, 0),
            (-1, 1),
            (0, 0),
            (2, 1),
            (0, 86401),
            (LAST_SECOND, LAST_SECOND + 1),
        ];
        let valid = [
            (0, 1),
            (0, 86400),
            (LAST_SECOND - 86400, LAST_SECOND),
            (LAST_SECOND - 1, LAST_SECOND),
        ];
        for path in ["/api/v1/live/data", "/api/v1/live/data/chart"] {
            for (from, to, accepted) in invalid
                .into_iter()
                .map(|(from, to)| (from, to, false))
                .chain(valid.into_iter().map(|(from, to)| (from, to, true)))
            {
                // An absent series is allowed; it gives an empty, valid result.
                let mut body = json!({"ids":[999],"from":from,"to":to});
                if path == "/api/v1/live/data" {
                    body["sort"] = json!("start");
                    body["desc"] = json!(false);
                }
                let response = app
                    .clone()
                    .oneshot(
                        Http::builder()
                            .method("POST")
                            .uri(path)
                            .header("host", "localhost")
                            .header(header::CONTENT_TYPE, "application/json")
                            .body(Body::from(body.to_string()))
                            .unwrap(),
                    )
                    .await
                    .unwrap();
                assert_eq!(
                    response.status(),
                    if accepted {
                        StatusCode::OK
                    } else {
                        StatusCode::BAD_REQUEST
                    },
                    "{path}, {from}..{to}"
                );
                assert_eq!(response.headers()[header::CACHE_CONTROL], "no-store");
                assert_eq!(response.headers()[header::CONTENT_TYPE], "application/json");
                let response: Value = serde_json::from_slice(
                    &axum::body::to_bytes(response.into_body(), 4096)
                        .await
                        .unwrap(),
                )
                .unwrap();
                let expected = if !accepted {
                    json!({"code":"invalid_request","message":"Choose a time span of at most 24 hours."})
                } else if path == "/api/v1/live/data" {
                    json!({"rows":[],"next":null,"legacy_rows":[]})
                } else {
                    json!({"covered":0,"legacy_unverified":0,"legacy_rows":[],"count":0,"points":[]})
                };
                assert_eq!(response, expected, "{path}, {from}..{to}");
            }
        }
    }

    #[tokio::test]
    async fn only_private_reads() {
        let app = router(fixture().await);
        let request = |host| {
            Http::builder()
                .uri("/api/v1/live/data")
                .header("host", host)
                .body(Body::empty())
                .unwrap()
        };
        assert_eq!(
            app.clone()
                .oneshot(request("external.example"))
                .await
                .unwrap()
                .status(),
            StatusCode::FORBIDDEN
        );
        let response = app.oneshot(request("localhost")).await.unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(response.headers()[header::CACHE_CONTROL], "no-store");
        assert!(
            Window {
                ids: vec![1],
                from: 0,
                to: 86401
            }
            .check()
            .is_err()
        );
    }
}
