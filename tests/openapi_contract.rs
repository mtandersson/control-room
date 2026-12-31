//! Exercise the real Axum handlers without credentials, network or retained data.
//! Only the per-test SQLite file contains the invented observations below.
use axum::{
    Router,
    body::{Body, to_bytes},
    http::{Request, header},
    response::Response,
};
use futures_util::StreamExt;
use serde_json::{Value, json};
use std::{collections::BTreeSet, sync::LazyLock, time::Duration};
use tokio::sync::watch;
use tower::ServiceExt;

static SPEC: LazyLock<Value> =
    LazyLock::new(|| serde_json::from_str(include_str!("../docs/api/openapi.json")).unwrap());

const JSON: &str = "application/json";
const PAGE: &str = "/api/v1/live/data";
const CHART: &str = "/api/v1/live/data/chart";
const EVENTS: &str = "/api/v1/live/changes";
const EUROPE: &str = "/api/v1/live/europe";
const BASEMAP: &str = "/api/v1/basemap";
const GETS: &[&str] = &[
    "/api/v1/zones",
    BASEMAP,
    "/api/v1/live/se",
    "/api/v1/live/europe?zone=SE4",
    "/api/v1/live/frequency",
    "/api/v1/live/production?zone=SE4&timeline=true",
    "/api/v1/live/mix?zone=SE4",
    "/api/v1/live/trend?zone=SE4",
    "/api/v1/live/usual?zone=SE4",
    PAGE,
];

fn op(uri: &str, method: &str) -> &'static Value {
    let path = uri.split('?').next().unwrap();
    SPEC["paths"][path]
        .get(method)
        .unwrap_or_else(|| panic!("missing {method} {path}"))
}
fn schema_at(operation: &Value, status: u16, media: &str) -> jsonschema::Validator {
    let response = &operation["responses"][status.to_string()];
    validator(&response["content"][media]["schema"])
}
fn validator(schema: &Value) -> jsonschema::Validator {
    assert!(!schema.is_null(), "no schema for this media type");
    // Preserve the document's local #/components/schemas references while
    // selecting just one request/response, not validating against the OAS itself.
    let wrapper = json!({"components": SPEC["components"], "allOf": [schema]});
    jsonschema::draft202012::options()
        .should_validate_formats(true)
        .build(&wrapper)
        .unwrap()
}

struct Fixture {
    app: Router,
    // Keep the stream open and SQLite alive until all requests have finished.
    _closing: watch::Sender<bool>,
    _dir: tempfile::TempDir,
    db: sqlx::SqlitePool,
}
impl Fixture {
    async fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("synthetic.sqlite");
        let (closing, rx) = watch::channel(false);
        let open = || {
            control_room::live::router(
                true,
                None,
                None,
                None,
                None,
                Some(db_path.clone().into()),
                rx.clone(),
            )
        };
        // Let production migrations create the schema first. Reopen after seeding
        // so the normal startup path restores the stale price into the map cache.
        drop(open().await.unwrap());
        let opts = sqlx::sqlite::SqliteConnectOptions::new().filename(&db_path);
        let db = sqlx::SqlitePool::connect_with(opts).await.unwrap();
        sqlx::raw_sql("
            INSERT INTO series VALUES(1,'physical_flow','border','A','B','','synthetic','MW'),
                                     (2,'day_ahead_price','zone','SE4','','','elprisetjustnu','EUR/MWh');
            WITH RECURSIVE n(i) AS (VALUES(0) UNION ALL SELECT i+1 FROM n WHERE i<101)
            INSERT INTO observations SELECT 1,i*20,i*20+10,0.0,0,1234 FROM n;
            INSERT INTO observations VALUES(2,unixepoch()-3600,unixepoch()+3600,0.0,0,unixepoch()-4000);
            INSERT INTO fetches VALUES('se/price/elprisetjustnu/SE4',unixepoch(),unixepoch()-4000,1,NULL,NULL);
        ").execute(&db).await.unwrap();
        let app = control_room::http::router().merge(open().await.unwrap());
        Self {
            app,
            _closing: closing,
            _dir: dir,
            db,
        }
    }
}

async fn send(
    app: &Router,
    uri: &str,
    host: Option<&str>,
    body: Option<(&str, String)>,
) -> Response {
    let mut request = Request::builder().uri(uri);
    if let Some(host) = host {
        request = request.header(header::HOST, host);
    }
    let body = if let Some((media, text)) = body {
        request = request.method("POST").header(header::CONTENT_TYPE, media);
        Body::from(text)
    } else {
        Body::empty()
    };
    app.clone()
        .oneshot(request.body(body).unwrap())
        .await
        .unwrap()
}
async fn success(app: &Router, uri: &str, body: Option<&Value>) -> Value {
    let operation = op(uri, if body.is_some() { "post" } else { "get" });
    if let Some(body) = body {
        validator(&operation["requestBody"]["content"][JSON]["schema"])
            .validate(body)
            .unwrap();
    }
    let response = send(
        app,
        uri,
        Some("localhost"),
        body.map(|v| (JSON, v.to_string())),
    )
    .await;
    assert_eq!(response.status(), 200, "{uri}");
    assert_eq!(response.headers()[header::CONTENT_TYPE], JSON, "{uri}");
    if uri.starts_with("/api/v1/live/") {
        assert_eq!(
            response.headers()[header::CACHE_CONTROL],
            "no-store",
            "{uri}"
        );
    }
    let bytes = to_bytes(response.into_body(), 4_000_000).await.unwrap();
    let value = serde_json::from_slice(&bytes).unwrap();
    schema_at(operation, 200, JSON)
        .validate(&value)
        .unwrap_or_else(|e| panic!("{uri} at {}: {e}", e.instance_path()));
    value
}

#[tokio::test]
async fn dashboard_operations_agree_with_their_wire_contract() {
    let f = Fixture::new().await;
    let actual: BTreeSet<_> = SPEC["paths"]
        .as_object()
        .unwrap()
        .iter()
        .flat_map(|(path, item)| {
            item.as_object()
                .unwrap()
                .keys()
                .filter(|k| {
                    matches!(
                        k.as_str(),
                        "get" | "post" | "put" | "delete" | "patch" | "head" | "options" | "trace"
                    )
                })
                .map(|m| (path.as_str(), m.as_str()))
        })
        .collect();
    let expected: BTreeSet<_> = GETS
        .iter()
        .map(|uri| (uri.split('?').next().unwrap(), "get"))
        .chain([(EVENTS, "get"), (PAGE, "post"), (CHART, "post")])
        .collect();
    assert_eq!(
        actual, expected,
        "update the wire cases for each new dashboard operation"
    );
    for &uri in GETS {
        let value = success(&f.app, uri, None).await;
        if uri == BASEMAP {
            assert_eq!(value, json!({"available": false, "url": null}));
            let schema = schema_at(op(uri, "get"), 200, JSON);
            assert!(
                !schema.is_valid(&json!({"available":false})),
                "url is required, even when null"
            );
            assert!(
                !schema.is_valid(&json!({"available":false,"url":null,"online_available":null}))
            );
        } else if uri.starts_with(EUROPE) {
            assert!(value["at"].is_null() && value.get("at").is_some());
            let zones = value["zones"].as_array().unwrap();
            let measured = zones.iter().find(|z| z["id"] == "SE4").unwrap();
            assert_eq!(measured["status"], "stale");
            assert_eq!(measured["price"]["value"], 0.0);
            assert_eq!(measured["source"], "elprisetjustnu");
            assert!(
                zones
                    .iter()
                    .any(|z| z["price"].is_null() && z.get("source").is_none())
            );
            let schema = schema_at(op(uri, "get"), 200, JSON);
            let mut broken = value.clone();
            let measured = broken["zones"]
                .as_array_mut()
                .unwrap()
                .iter_mut()
                .find(|zone| zone["id"] == "SE4")
                .unwrap();
            measured["price"]["value"] = json!("0");
            assert!(
                !schema.is_valid(&broken),
                "non-null prices must contain a numeric interval"
            );
            let mut broken = value;
            broken.as_object_mut().unwrap().remove("at");
            assert!(!schema.is_valid(&broken), "at may be null but not omitted");
            broken["at"] = json!("not a timestamp");
            assert!(!schema.is_valid(&broken), "at must be RFC 3339");
        } else if uri.starts_with("/api/v1/live/production") {
            let schema = schema_at(op(uri, "get"), 200, JSON);
            let mut broken = value;
            assert!(broken.get("generation_note").is_some());
            assert!(broken.get("generation_name").is_some());
            assert!(broken.get("partial").is_none());
            assert!(broken.get("consumption_partial").is_none());
            broken.as_object_mut().unwrap().remove("generation_note");
            assert!(
                !schema.is_valid(&broken),
                "generation note may be null but not omitted"
            );
        } else if uri.starts_with("/api/v1/live/trend") {
            let schema = schema_at(op(uri, "get"), 200, JSON);
            let mut broken = value;
            assert!(broken["load"].get("note").is_some());
            assert!(broken["load"]["sources"].is_array());
            broken["load"].as_object_mut().unwrap().remove("note");
            assert!(
                !schema.is_valid(&broken),
                "trend note may be null but not omitted"
            );
        }
    }
    let online = control_room::http::router_with_basemap(
        control_room::basemap::Basemap::unavailable().with_online_context(true),
    );
    assert_eq!(
        success(&online, BASEMAP, None).await["online_available"],
        true
    );
}

#[test]
fn new_history_detail_schemas_distinguish_omission_from_null() {
    let type_series = validator(&json!({"$ref": "#/components/schemas/TypeSeries"}));
    let mut series = json!({"type":"solar","points":[{"start":"2026-01-01T00:00:00Z","end":"2026-01-01T00:15:00Z","value":0.0}]});
    assert!(type_series.is_valid(&series));
    series["partial"] = json!({"from":"2026-01-01T00:00:00Z","missing":["invented source"]});
    type_series.validate(&series).unwrap();
    series["partial"] = Value::Null;
    assert!(!type_series.is_valid(&series));

    let day_schema = validator(&json!({"$ref":"#/components/schemas/TrendDay"}));
    let mut day = json!({"date":"2026-01-01","mean":0.0,"min":0.0,"max":0.0,"partial":true});
    day_schema.validate(&day).unwrap();
    day["missing"] = json!("invented source");
    day_schema.validate(&day).unwrap();
    day["missing"] = Value::Null;
    assert!(!day_schema.is_valid(&day));
    assert!(SPEC["components"]["schemas"]["PartialSeries"].is_null());
    assert!(SPEC["components"]["schemas"]["TrendDay"]["properties"]["seconds"].is_null());
}

#[tokio::test]
async fn explorer_tuples_nulls_and_cursors_survive_a_round_trip() {
    let f = Fixture::new().await;
    let window = json!({"ids":[1],"from":0,"to":2040});
    let chart = success(&f.app, CHART, Some(&window)).await;
    assert_eq!(chart["count"], 102);
    assert_eq!(chart["covered"], 1020);
    assert_eq!(chart["points"][0], json!([1, 0, 10, 0.0, 0, 1234]));
    // An ordinary page has 100 rows: numeric values, string keys, and null
    // keys on missing spans (filter down to the gaps to reach a null cursor).
    let page_schema = schema_at(op(PAGE, "post"), 200, JSON);
    let request_schema = validator(&op(PAGE, "post")["requestBody"]["content"][JSON]["schema"]);
    for (sort, status, key) in [
        ("value", None, json!(0.0)),
        ("area", None, json!("A → B")),
        ("value", Some("Missing"), Value::Null),
    ] {
        let mut req = window.clone();
        req["sort"] = json!(sort);
        req["desc"] = json!(false);
        if let Some(status) = status {
            req["status"] = json!(status);
        }
        let page = success(&f.app, PAGE, Some(&req)).await;
        assert_eq!(page["rows"].as_array().unwrap().len(), 100);
        assert!(page["next"].get("key").is_some());
        assert_eq!(page["next"]["key"], key);
        req["after"] = page["next"].clone();
        let next = success(&f.app, PAGE, Some(&req)).await;
        assert!(!next["rows"].as_array().unwrap().is_empty());
        if status.is_some() {
            assert_eq!(page["rows"][0], json!([1, 10, 20, null, null, null]));
            assert!(next.get("next").unwrap().is_null());
        }
        let mut bad = page;
        bad["rows"][0].as_array_mut().unwrap().pop();
        assert!(!page_schema.is_valid(&bad), "fixed length tuple");
        req["after"]["key"] = json!([true]);
        assert!(!request_schema.is_valid(&req), "cursor keys are scalars");
    }
}

#[tokio::test]
async fn change_stream_is_not_a_json_http_response() {
    let f = Fixture::new().await;
    let response = send(&f.app, EVENTS, Some("localhost"), None).await;
    assert_eq!(response.status(), 200);
    assert_eq!(
        response.headers()[header::CONTENT_TYPE],
        "text/event-stream"
    );
    assert_eq!(response.headers()["x-accel-buffering"], "no");
    let operation = op(EVENTS, "get");
    assert!(operation["responses"]["200"]["content"].get(JSON).is_none());
    let schema = schema_at(operation, 200, "text/event-stream");
    let mut chunks = response.into_body().into_data_stream();
    let first = tokio::time::timeout(Duration::from_secs(2), chunks.next())
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    let frame = std::str::from_utf8(&first)
        .unwrap()
        .strip_suffix("\n\n")
        .unwrap();
    let data: Value = serde_json::from_str(frame.strip_prefix("data:").unwrap()).unwrap();
    assert_eq!(
        data,
        json!([]),
        "a new connection starts with an unnamed heartbeat"
    );
    schema.validate(&data).unwrap();
    assert!(schema.is_valid(&json!(["europe", "sweden"])));
    assert!(!schema.is_valid(&json!(["unknown"])));
}

/// Every error is the same kind of JSON, and described for the operation.
async fn error(
    app: &Router,
    uri: &str,
    host: Option<&str>,
    body: Option<(&str, String)>,
    expected: (u16, &str),
) -> String {
    let operation = op(uri, if body.is_some() { "post" } else { "get" });
    let response = send(app, uri, host, body).await;
    let (status, code) = expected;
    assert_eq!(response.status().as_u16(), status, "{uri}");
    let error = error_body(response).await;
    schema_at(operation, status, JSON)
        .validate(&error)
        .unwrap_or_else(|e| panic!("{uri}, {status}: {e}"));
    assert_eq!(error["code"], code, "{uri}");
    error["message"].as_str().unwrap().to_owned()
}
async fn error_body(response: Response) -> Value {
    assert_eq!(response.headers()[header::CONTENT_TYPE], JSON);
    assert_eq!(response.headers()[header::CACHE_CONTROL], "no-store");
    let bytes = to_bytes(response.into_body(), 32_768).await.unwrap();
    let error: Value = serde_json::from_slice(&bytes).unwrap();
    assert!(!error["message"].as_str().unwrap().is_empty());
    error
}

#[tokio::test]
async fn errors_are_json_and_reveal_nothing_to_other_hosts() {
    let f = Fixture::new().await;
    let app = &f.app;
    let local = Some("localhost");
    let chart = json!({"ids":[1],"from":0,"to":60});
    let page = json!({"ids":[1],"from":0,"to":60,"sort":"start","desc":false});
    let json_body = |body: &Value| Some((JSON, body.to_string()));
    let denied = (403, "access_denied");
    for host in [None, Some("remote.invalid")] {
        for &uri in GETS
            .iter()
            .filter(|u| u.starts_with("/api/v1/live/"))
            .chain([&EVENTS])
        {
            error(app, uri, host, None, denied).await;
        }
        for (uri, body) in [(PAGE, &page), (CHART, &chart)] {
            error(app, uri, host, json_body(body), denied).await;
            // The host is checked before anything else is looked at.
            error(app, uri, host, Some((JSON, "{".into())), denied).await;
        }
        let malformed = "/api/v1/live/europe?at=not-a-date";
        error(app, malformed, host, None, denied).await;
    }
    let invalid = |status| (status, "invalid_request");
    let malformed = "/api/v1/live/europe?at=not-a-date";
    let message = error(app, malformed, local, None, invalid(400)).await;
    assert!(message.contains("at"), "{message}");
    for path in ["production", "mix", "trend", "usual"] {
        let uri = format!("/api/v1/live/{path}");
        let message = error(app, &uri, local, None, invalid(400)).await;
        assert!(message.contains("zone"), "{message}");
        let uri = format!("{uri}?zone=UNKNOWN");
        error(app, &uri, local, None, (404, "unknown_zone")).await;
    }
    let level = "/api/v1/live/mix?zone=DE_LU&level=zone";
    error(app, level, local, None, (404, "unknown_level")).await;
    for (uri, body) in [(PAGE, &page), (CHART, &chart)] {
        let text = Some(("text/plain", body.to_string()));
        error(app, uri, local, text, invalid(415)).await;
        let broken = Some((JSON, "{".into()));
        error(app, uri, local, broken, invalid(400)).await;
        error(app, uri, local, json_body(&json!({})), invalid(422)).await;
        for (field, value) in [("to", json!(86401)), ("ids", json!([]))] {
            let mut wrong = body.clone();
            wrong[field] = value;
            error(app, uri, local, json_body(&wrong), invalid(400)).await;
        }
    }
    let mut search = page.clone();
    search["search"] = json!("x".repeat(513));
    error(app, PAGE, local, json_body(&search), invalid(400)).await;
    // Axum's JSON extractor enforces its ordinary 2 MiB limit.
    let large = Some((JSON, " ".repeat(2 * 1024 * 1024 + 1)));
    error(app, CHART, local, large, invalid(413)).await;
    // A database that cannot be read is an error, not an empty chart, and the
    // statement and the table stay in the server.
    sqlx::raw_sql("DROP TABLE observations; DROP TABLE fetches")
        .execute(&f.db)
        .await
        .unwrap();
    let unavailable = (503, "database_unavailable");
    for (uri, body) in [
        (CHART, json_body(&chart)),
        (PAGE, json_body(&page)),
        ("/api/v1/live/europe?at=2026-01-01T00:00:00Z", None),
        ("/api/v1/live/production?zone=SE4", None),
        ("/api/v1/live/trend?zone=SE4", None),
        ("/api/v1/live/mix?zone=SE4", None),
        ("/api/v1/live/usual?zone=SE4", None),
    ] {
        let message = error(app, uri, local, body, unavailable).await;
        assert!(!message.contains("observations"), "{message}");
    }
}

#[tokio::test]
async fn unknown_addresses_and_methods_have_the_same_errors() {
    let f = Fixture::new().await;
    let schema = validator(&json!({"$ref": "#/components/schemas/ApiError"}));
    for (uri, posted, status, code) in [
        ("/api/v1/no-such-route", false, 404, "not_found"),
        ("/api/v1/no-such-route", true, 404, "not_found"),
        ("/api/v1/zones", true, 405, "method_not_allowed"),
        ("/api/v1/live/se", true, 405, "method_not_allowed"),
        (CHART, false, 405, "method_not_allowed"),
    ] {
        let body = posted.then(|| (JSON, "{}".to_owned()));
        let response = send(&f.app, uri, Some("localhost"), body).await;
        assert_eq!(response.status().as_u16(), status, "{uri}");
        let error = error_body(response).await;
        schema.validate(&error).unwrap();
        assert_eq!(error["code"], code, "{uri}");
    }
}
