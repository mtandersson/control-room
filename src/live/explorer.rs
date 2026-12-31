//! Owner-only inspection. Neither endpoint contacts providers or schedules reads.
use super::net::loopback_host;
use crate::{rights::private_live::can_cache_live, store::Store};
use axum::{
    Json, Router,
    extract::State,
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::{AssertSqlSafe, Row};
use ts_rs::TS;

pub(super) fn router(store: Store) -> Router {
    Router::new()
        .route("/api/v1/live/data", get(catalog).post(page))
        .route("/api/v1/live/data/chart", post(chart))
        .with_state(store)
}

fn allowed(headers: &HeaderMap) -> bool {
    loopback_host(headers) && can_cache_live()
}
fn reply(result: Result<impl Serialize, sqlx::Error>) -> Response {
    match result {
        Ok(v) => ([(header::CACHE_CONTROL, "no-store")], Json(v)).into_response(),
        Err(_) => StatusCode::SERVICE_UNAVAILABLE.into_response(),
    }
}
#[derive(Serialize, TS)]
#[cfg_attr(test, derive(utoipa::ToSchema))]
#[ts(rename = "StoredSeries")]
#[cfg_attr(test, schema(as = StoredSeries))]
pub(super) struct Series {
    id: i64,
    measure: String,
    area_kind: String,
    area: String,
    /// Empty unless it is between two areas.
    to_area: String,
    variant: String,
    source: String,
    unit: String,
}
/// Series, start, end, value, whether it is estimated and when it was stored.
/// The times are Unix seconds. The last three are null where nothing is stored.
#[derive(Serialize, TS)]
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
            .description(Some("Series ID, start epoch seconds, end epoch seconds, value, estimated (integer), stored epoch seconds. Last three null for gaps."))
            .prefix_items::<_, Schema>([integer().into(), integer().into(), integer().into(), nullable_number.into(), nullable_integer().into(), nullable_integer().into()])
            .items(ArrayItems::False)
            .min_items(Some(6))
            .max_items(Some(6))
            .into()
    }
}
#[cfg(test)]
impl utoipa::ToSchema for Observation {}

/// What is stored of the chosen series in a window of time.
#[derive(Serialize, TS)]
#[cfg_attr(test, derive(utoipa::ToSchema))]
#[ts(rename = "StoredSummary")]
#[cfg_attr(test, schema(as = StoredSummary))]
pub(super) struct Summary {
    /// Seconds with a value, summed over the series.
    covered: i64,
    count: i64,
    /// Empty where there are too many to draw.
    points: Vec<Observation>,
}
#[derive(Serialize, TS)]
#[cfg_attr(test, derive(utoipa::ToSchema))]
#[ts(rename = "StoredPage")]
#[cfg_attr(test, schema(as = StoredPage))]
pub(super) struct Page {
    rows: Vec<Observation>,
    /// Where the next page begins.
    #[cfg_attr(test, schema(required = true))]
    next: Option<Cursor>,
}

#[cfg_attr(test, utoipa::path(
    get,
    path = "/api/v1/live/data",
    operation_id = "getStoredSeries",
    responses(
        (status = 200, description = "Successful response", body = Vec<Series>, content_type = "application/json", headers(("Cache-Control" = String, description = "no-store"))),
        (status = 403, description = "Private live access denied"),
        (status = 503, description = "Stored data temporarily unavailable"),
    )
))]
async fn catalog(State(store): State<Store>, headers: HeaderMap) -> Response {
    if !allowed(&headers) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let rows=sqlx::query_as::<_,(i64,String,String,String,String,String,String,String)>(
        "SELECT id,measure,area_kind,area,to_area,variant,source,unit FROM series ORDER BY measure,area,to_area,source,variant")
        .fetch_all(store.reader_pool()).await;
    reply(rows.map(|rows| {
        rows.into_iter()
            .map(
                |(id, measure, area_kind, area, to_area, variant, source, unit)| Series {
                    id,
                    measure,
                    area_kind,
                    area,
                    to_area,
                    variant,
                    source,
                    unit,
                },
            )
            .collect::<Vec<_>>()
    }))
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(utoipa::ToSchema))]
#[cfg_attr(test, schema(as = StoredWindow))]
struct Window {
    #[cfg_attr(test, schema(min_items = 1, max_items = 4096))]
    ids: Vec<i64>,
    from: i64,
    to: i64,
}
impl Window {
    fn valid(&self) -> bool {
        !self.ids.is_empty()
            && self.ids.len() <= 4096
            && self.from >= 0
            && self.to <= 253402300799
            && (1..=86400).contains(&(self.to - self.from))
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
#[cfg_attr(test, utoipa::path(
    post,
    path = "/api/v1/live/data/chart",
    operation_id = "getStoredSummary",
    request_body = Window,
    responses(
        (status = 200, description = "Successful response", body = Summary, content_type = "application/json", headers(("Cache-Control" = String, description = "no-store"))),
        (status = 400, description = "Invalid request parameters or body constraints; semantic rejections may have an empty body", body = String, content_type = "text/plain"),
        (status = 403, description = "Private live access denied"),
        (status = 413, description = "Request body exceeds Axum body limit", body = String, content_type = "text/plain"),
        (status = 415, description = "Content-Type must be application/json", body = String, content_type = "text/plain"),
        (status = 422, description = "JSON body does not match request schema", body = String, content_type = "text/plain"),
        (status = 503, description = "Stored data temporarily unavailable"),
    )
))]
async fn chart(State(store): State<Store>, headers: HeaderMap, Json(w): Json<Window>) -> Response {
    if !allowed(&headers) {
        return StatusCode::FORBIDDEN.into_response();
    }
    if !w.valid() {
        return StatusCode::BAD_REQUEST.into_response();
    }
    reply(summary(&store, &w).await)
}
async fn summary(store: &Store, w: &Window) -> Result<Summary, sqlx::Error> {
    let ids = json!(w.ids).to_string();
    let mut tx = store.reader_pool().begin().await?;
    let (covered, count): (i64, i64) = sqlx::query_as(AssertSqlSafe(format!(
        "{READ}
    SELECT coalesce(sum(min(end_s,?3)-max(start_s,?2)),0),count(*) FROM stored"
    )))
    .bind(&ids)
    .bind(w.from)
    .bind(w.to)
    .fetch_one(&mut *tx)
    .await?;
    let points = if w.ids.len() <= 8 && count <= 5000 {
        sqlx::query_as::<_,(i64,i64,i64,f64,i64,i64)>(AssertSqlSafe(format!("{READ}
        SELECT series_id,start_s,end_s,value,estimated,written_s FROM stored ORDER BY series_id,start_s")))
            .bind(ids).bind(w.from).bind(w.to).fetch_all(&mut *tx).await?
    } else {
        vec![]
    };
    let points = points
        .into_iter()
        .map(|(series, start, end, value, estimated, written)| {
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
        count,
        points,
    })
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(utoipa::ToSchema))]
#[cfg_attr(test, schema(as = StoredSort))]
#[serde(rename_all = "snake_case")]
enum Sort {
    Start,
    Area,
    Source,
    Variant,
    Value,
    Status,
    Written,
}
impl Sort {
    fn column(&self) -> &'static str {
        match self {
            Self::Start => "start_s",
            Self::Area => "place",
            Self::Source => "source",
            Self::Variant => "variant",
            Self::Value => "value",
            Self::Status => "status",
            Self::Written => "written_s",
        }
    }
}
#[derive(Deserialize, Serialize, TS)]
#[cfg_attr(test, derive(utoipa::ToSchema))]
struct Cursor {
    #[ts(type = "number | string | null")]
    #[cfg_attr(test, schema(schema_with = super::api::cursor_key))]
    key: Value,
    series_id: i64,
    start_s: i64,
}
#[derive(Deserialize)]
#[cfg_attr(test, derive(utoipa::ToSchema))]
#[cfg_attr(test, schema(as = StoredRequest))]
struct Request {
    #[serde(flatten)]
    window: Window,
    sort: Sort,
    desc: bool,
    #[serde(default)]
    export: bool,
    after: Option<Cursor>,
    status: Option<String>,
    min: Option<f64>,
    max: Option<f64>,
    search: Option<String>,
}
#[cfg_attr(test, utoipa::path(
    post,
    path = "/api/v1/live/data",
    operation_id = "getStoredPage",
    request_body = Request,
    responses(
        (status = 200, description = "Successful response", body = Page, content_type = "application/json", headers(("Cache-Control" = String, description = "no-store"))),
        (status = 400, description = "Invalid request parameters or body constraints; semantic rejections may have an empty body", body = String, content_type = "text/plain"),
        (status = 403, description = "Private live access denied"),
        (status = 413, description = "Request body exceeds Axum body limit", body = String, content_type = "text/plain"),
        (status = 415, description = "Content-Type must be application/json", body = String, content_type = "text/plain"),
        (status = 422, description = "JSON body does not match request schema", body = String, content_type = "text/plain"),
        (status = 503, description = "Stored data temporarily unavailable"),
    )
))]
async fn page(State(store): State<Store>, headers: HeaderMap, Json(q): Json<Request>) -> Response {
    if !allowed(&headers) {
        return StatusCode::FORBIDDEN.into_response();
    }
    if !q.window.valid() || q.search.as_ref().is_some_and(|s| s.len() > 512) {
        return StatusCode::BAD_REQUEST.into_response();
    }
    reply(observations(&store, &q).await)
}

// The sentinel closes the last gap, including a completely empty window.
// Only gap boundaries are clipped. Stored observations retain their raw times.
const INTERVALS:&str=",
edges AS (
 SELECT series_id,start_s,end_s FROM stored
 UNION ALL SELECT id,?3,?3 FROM selected
), gaps AS (
 SELECT series_id,lag(end_s,1,?2) OVER(PARTITION BY series_id ORDER BY start_s) AS lo,start_s AS hi FROM edges
), spans(series_id,start_s,end_s,value,estimated,written_s) AS (
 SELECT series_id,start_s,end_s,value,estimated,written_s FROM stored
 UNION ALL SELECT series_id,lo,hi,NULL,NULL,NULL FROM gaps WHERE lo<hi
), labeled AS (
 SELECT spans.*,area||CASE WHEN to_area='' THEN '' ELSE ' → '||to_area END AS place,source,variant,
 CASE estimated WHEN 0 THEN 'Recorded' WHEN 1 THEN 'Estimated' ELSE 'Missing' END AS status
 FROM spans JOIN selected ON selected.id=series_id
)";
async fn observations(store: &Store, q: &Request) -> Result<Page, sqlx::Error> {
    // Only fixed SQL fragments enter the statement. Ties use the real composite
    // primary key, including for descending order. Null keys always come last.
    let limit: usize = if q.export { 50_000 } else { 100 };
    let key = q.sort.column();
    let (dir, op) = if q.desc { ("DESC", "<") } else { ("ASC", ">") };
    let sql=format!("{READ}{INTERVALS}
    SELECT series_id,start_s,end_s,value,estimated,written_s,{key} AS sort_key FROM labeled
    WHERE (?4 IS NULL OR status=?4) AND (?5 IS NULL OR value>=?5) AND (?6 IS NULL OR value<=?6)
    AND (?7='' OR instr(lower(place||' '||source||' '||variant||' '||coalesce(value,'')),lower(?7))>0)
    AND (?8 IS NULL OR ({key} IS NULL AND ?9 IS NOT NULL) OR {key} {op} ?9
         OR ({key} IS ?9 AND (series_id,start_s)>(?8,?10)))
    ORDER BY {key} {dir} NULLS LAST,series_id,start_s LIMIT ?11");
    let w = &q.window;
    let after = q.after.as_ref();
    let query = sqlx::query(AssertSqlSafe(sql))
        .bind(json!(w.ids).to_string())
        .bind(w.from)
        .bind(w.to)
        .bind(q.status.as_deref())
        .bind(q.min)
        .bind(q.max)
        .bind(q.search.as_deref().unwrap_or(""))
        .bind(after.map(|c| c.series_id));
    let cursor = after.map(|c| &c.key).unwrap_or(&Value::Null);
    let query = match q.sort {
        Sort::Start | Sort::Written => query.bind(cursor.as_i64()),
        Sort::Value => query.bind(cursor.as_f64()),
        _ => query.bind(cursor.as_str()),
    };
    let rows = query
        .bind(after.map(|c| c.start_s))
        .bind((limit + 1) as i64)
        .fetch_all(store.reader_pool())
        .await?;
    let mut items = Vec::new();
    let mut next = None;
    for r in rows.iter().take(limit) {
        let series_id = r.try_get::<i64, _>(0)?;
        let start_s = r.try_get::<i64, _>(1)?;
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
                Sort::Start | Sort::Written => json!(r.try_get::<Option<i64>, _>(6)?),
                Sort::Value => json!(r.try_get::<Option<f64>, _>(6)?),
                _ => json!(r.try_get::<String, _>(6)?),
            };
            next = Some(Cursor {
                key,
                series_id,
                start_s,
            });
        }
    }
    Ok(Page { rows: items, next })
}

#[cfg(test)]
pub(super) fn openapi() -> utoipa::openapi::OpenApi {
    #[derive(utoipa::OpenApi)]
    #[openapi(paths(catalog, page, chart))]
    struct Api;
    <Api as utoipa::OpenApi>::openapi()
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{body::Body, http::Request as Http};
    use tower::ServiceExt;
    // As the page gets them.
    async fn summary(store: &Store, w: &Window) -> Result<Value, sqlx::Error> {
        let summary = super::summary(store, w).await?;
        Ok(serde_json::to_value(summary).unwrap())
    }
    async fn observations(store: &Store, q: &Request) -> Result<Value, sqlx::Error> {
        let page = super::observations(store, q).await?;
        Ok(serde_json::to_value(page).unwrap())
    }
    async fn fixture() -> Store {
        let store = Store::in_memory().await.unwrap();
        sqlx::raw_sql("INSERT INTO series VALUES(1,'physical_flow','border','SE3','SE4','','a','MW'),(2,'physical_flow','border','SE3','SE4','','b','MW');
 WITH RECURSIVE n(i) AS (VALUES(0) UNION ALL SELECT i+1 FROM n WHERE i<101)
 INSERT INTO observations SELECT 1,i*60,i*60+60,CASE i WHEN 0 THEN -2.0 ELSE 0.0 END,0,123 FROM n;
 INSERT INTO observations VALUES(2,120,180,4.0,1,124);").execute(store.reader_pool()).await.unwrap();
        store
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
                let rows = first["rows"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .chain(second["rows"].as_array().unwrap());
                let keys: std::collections::BTreeSet<_> = rows
                    .map(|r| (r[0].as_i64().unwrap(), r[1].as_i64().unwrap()))
                    .collect();
                assert_eq!(keys.len(), 106);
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
            !Window {
                ids: vec![1],
                from: 0,
                to: 86401
            }
            .valid()
        );
    }
}
