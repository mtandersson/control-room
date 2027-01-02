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
const HISTORY: &str = "/api/v1/live/data/history";
const CHART: &str = "/api/v1/live/data/chart";
const EVENTS: &str = "/api/v1/live/changes";
const EUROPE: &str = "/api/v1/live/europe";
const BASEMAP: &str = "/api/v1/basemap";
const GETS: &[&str] = &[
    "/api/v1/zones",
    BASEMAP,
    "/api/v1/live/se",
    "/api/v1/live/europe?zone=SE4",
    "/api/v1/live/links/SE3-SE4",
    "/api/v1/live/links/SE3-SE4/normal?source=svk&at=2024-01-02T00%3A00%3A00Z&partial=true",
    "/api/v1/live/frequency",
    "/api/v1/live/production?zone=SE4&timeline=true",
    "/api/v1/live/mix?zone=SE4",
    "/api/v1/live/trend?zone=SE4",
    "/api/v1/live/usual?zone=SE4",
    "/api/v1/live/zone-history?zone=SE4&at=2024-01-02T00%3A00%3A00Z",
    "/api/v1/live/price-chart?zone=SE4&from=2024-01-01T00%3A00%3A00Z&to=2024-01-02T00%3A00%3A00Z",
    "/api/v1/live/coverage",
    PAGE,
];

fn contract_path(uri: &str) -> &str {
    match uri.split('?').next().unwrap() {
        "/api/v1/live/links/SE3-SE4" => "/api/v1/live/links/{id}",
        "/api/v1/live/links/SE3-SE4/normal" => "/api/v1/live/links/{id}/normal",
        path => path,
    }
}

fn op(uri: &str, method: &str) -> &'static Value {
    let path = contract_path(uri);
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
        control_room::live::migrate_database(Some(db_path.clone().into()))
            .await
            .unwrap();
        let opts = sqlx::sqlite::SqliteConnectOptions::new().filename(&db_path);
        let db = sqlx::SqlitePool::connect_with(opts).await.unwrap();
        sqlx::raw_sql("
            INSERT INTO series VALUES(1,'physical_flow','border','AT','CH','','entsoe','MW'),
                                     (2,'day_ahead_price','zone','SE4','','','elprisetjustnu','EUR/MWh');
            WITH RECURSIVE n(i) AS (VALUES(0) UNION ALL SELECT i+1 FROM n WHERE i<101)
            INSERT INTO observations(series_id,start_s,end_s,value,estimated,written_s) SELECT 1,i*20,i*20+10,0.0,0,1234 FROM n;
            INSERT INTO observations(series_id,start_s,end_s,value,estimated,written_s) VALUES(2,unixepoch()-3600,unixepoch()+3600,0.0,0,unixepoch()-4000);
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
        .map(|uri| (contract_path(uri), "get"))
        .chain([
            (EVENTS, "get"),
            (PAGE, "post"),
            (CHART, "post"),
            (HISTORY, "post"),
        ])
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
        } else if uri.starts_with("/api/v1/live/links/SE3-SE4/normal") {
            assert_eq!(value["source_id"], "svk");
            assert_eq!(value["partial"], true);
            assert_eq!(value["hours"].as_array().unwrap().len(), 25);
            assert!(
                value["hours"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .all(|h| h["range"].is_null())
            );
            let schema = schema_at(op(uri, "get"), 200, JSON);
            let mut broken = value;
            broken["hours"][0].as_object_mut().unwrap().remove("range");
            assert!(
                !schema.is_valid(&broken),
                "unavailable normal range must be explicit null"
            );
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
async fn explorer_all_history_pages_are_actual_rows_across_dates() {
    let f = Fixture::new().await;
    sqlx::raw_sql("INSERT INTO series VALUES(3,'exchange_rate','currency','SEK','','','ecb','SEK/EUR'),(4,'physical_flow','border','AT','CH','','unknown','MW'),(5,'physical_flow','border','AT','CH','','svk','MW');
       WITH RECURSIVE n(i) AS (VALUES(0) UNION ALL SELECT i+1 FROM n WHERE i<101)
       INSERT INTO observations(series_id,start_s,end_s,value,estimated,written_s,grid_interval_unverified)
       SELECT s.id,i*86400,i*86400+60,CASE s.id WHEN 4 THEN 999 ELSE i END,i%2,1234,i%2 FROM n,series s WHERE s.id IN(3,4,5);").execute(&f.db).await.unwrap();
    for sort in [
        "start", "area", "source", "variant", "value", "unit", "status", "written", "latest",
    ] {
        for desc in [false, true] {
            let mut req = json!({"ids":[1,3,4,5,9876],"desc":desc,"sort":sort});
            let history_schema =
                validator(&op(HISTORY, "post")["requestBody"]["content"][JSON]["schema"]);
            assert!(history_schema.is_valid(&req));
            let mut rows = Vec::new();
            let mut legacy = Vec::new();
            loop {
                let page = success(&f.app, HISTORY, Some(&req)).await;
                let part = page["rows"].as_array().unwrap();
                assert!(part.len() <= 100);
                rows.extend(part.iter().cloned());
                legacy.extend(page["legacy_rows"].as_array().unwrap().iter().cloned());
                if page["next"].is_null() {
                    break;
                }
                assert!(!part.is_empty());
                req["after"] = page["next"].clone();
                assert!(rows.len() < 400);
            }
            // SVK may expose only Swedish areas; AT/CH is denied. Compute expected
            // for exact allowed series and preserve every stored row incl zero.
            assert_eq!(rows.len(), 204);
            assert!(
                rows.iter()
                    .all(|r| r[3].is_number() && (r[0] == 1 || r[0] == 3))
            );
            assert_eq!(legacy.len(), 51);
            let mut expected = rows.clone();
            let key = |r: &Value| match sort {
                "start" => r[1].clone(),
                "written" => r[5].clone(),
                "value" => r[3].clone(),
                // Fixture 1 is the permitted AT → CH series, 3 the ECB rate.
                "area" => json!(if r[0] == 1 { "AT → CH" } else { "SEK" }),
                "source" => json!(if r[0] == 1 { "entsoe" } else { "ecb" }),
                "variant" => json!(""),
                "unit" => json!(if r[0] == 1 { "MW" } else { "SEK/EUR" }),
                "status" => json!(if r[0] == 3 && r[4] == 1 {
                    "Unverified legacy"
                } else if r[4] == 1 {
                    "Estimated"
                } else {
                    "Recorded"
                }),
                "latest" => {
                    if r[0] == 3 {
                        json!(100 * 86400)
                    } else {
                        Value::Null
                    }
                }
                _ => unreachable!(),
            };
            expected.sort_by(|a, b| {
                let (ak, bk) = (key(a), key(b));
                let order = match (&ak, &bk) {
                    (Value::Null, Value::Null) => std::cmp::Ordering::Equal,
                    (Value::Null, _) => std::cmp::Ordering::Greater,
                    (_, Value::Null) => std::cmp::Ordering::Less,
                    _ => {
                        let ord = if ak.is_number() {
                            ak.as_f64()
                                .unwrap()
                                .partial_cmp(&bk.as_f64().unwrap())
                                .unwrap()
                        } else {
                            ak.as_str().unwrap().cmp(bk.as_str().unwrap())
                        };
                        if desc { ord.reverse() } else { ord }
                    }
                };
                order.then_with(|| {
                    (a[0].as_i64().unwrap(), a[1].as_i64().unwrap())
                        .cmp(&(b[0].as_i64().unwrap(), b[1].as_i64().unwrap()))
                })
            });
            assert_eq!(rows, expected, "{sort} {desc}");
            assert_eq!(
                rows.iter()
                    .map(|r| (r[0].as_i64(), r[1].as_i64()))
                    .collect::<BTreeSet<_>>()
                    .len(),
                204
            );
            assert!(rows.iter().any(|r| r[0] == 3 && r[1] == 101 * 86400));
        }
    }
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
        ("area", None, json!("AT → CH")),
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
async fn explorer_legacy_grid_retains_raw_values_but_not_covered_time() {
    let f = Fixture::new().await;
    sqlx::query("UPDATE observations SET grid_interval_unverified=1,estimated=1,value=-42.0 WHERE series_id=1 AND start_s=0")
        .execute(&f.db).await.unwrap();
    let window = json!({"ids":[1],"from":0,"to":40});
    let chart = success(&f.app, CHART, Some(&window)).await;
    assert_eq!(chart["covered"], 10);
    assert_eq!(chart["legacy_unverified"], 10);
    assert_eq!(chart["legacy_rows"], json!([{"series_id":1,"start_s":0}]));
    assert_eq!(chart["points"][0], json!([1, 0, 10, -42.0, 1, 1234]));
    let mut request = window.clone();
    request["status"] = json!("Unverified legacy");
    request["sort"] = json!("start");
    request["desc"] = json!(false);
    let page = success(&f.app, PAGE, Some(&request)).await;
    assert_eq!(page["rows"], json!([[1, 0, 10, -42.0, 1, 1234]]));
    assert_eq!(page["legacy_rows"], chart["legacy_rows"]);
}

#[tokio::test]
async fn explorer_sort_keys_are_validated_and_pages_match_export_in_both_directions() {
    let f = Fixture::new().await;
    for sort in [
        "start", "written", "value", "area", "source", "variant", "status",
    ] {
        for desc in [false, true] {
            for status in [None, Some("Missing")] {
                let mut req =
                    json!({"ids":[1],"from":0,"to":2040,"sort":sort,"desc":desc,"status":status});
                let mut paged = Vec::new();
                let mut keys = Vec::new();
                loop {
                    let page = success(&f.app, PAGE, Some(&req)).await;
                    paged.extend(page["rows"].as_array().unwrap().iter().cloned());
                    if page["next"].is_null() {
                        break;
                    }
                    assert!(keys.len() < 5, "cursor did not advance");
                    keys.push(page["next"]["key"].clone());
                    req["after"] = page["next"].clone();
                }
                req["after"] = Value::Null;
                req["export"] = json!(true);
                let exported = success(&f.app, PAGE, Some(&req)).await;
                assert_eq!(json!(paged), exported["rows"], "{sort} {desc} {status:?}");
                if status.is_some() && ["value", "written"].contains(&sort) {
                    assert_eq!(keys, [Value::Null]);
                }
                if status.is_none() && ["value", "written"].contains(&sort) {
                    assert_eq!(keys.len(), 2);
                    assert!(keys[1].is_null(), "trailing null page");
                }
            }
        }
    }

    // Every mismatched key gets the typed semantic 400, including otherwise
    // valid scalar shapes advertised by the common wire schema. True null
    // cursors are valid only for the two nullable sort columns.
    for (sort, bad) in [
        ("start", json!("1234")),
        ("start", json!(1.25)),
        ("start", json!(1.0)),
        ("start", json!(u64::MAX)),
        ("start", Value::Null),
        ("written", json!("1234")),
        ("written", json!(1.25)),
        ("value", json!("1")),
        ("area", json!(1)),
        ("area", Value::Null),
        ("source", json!(1.25)),
        ("source", Value::Null),
        ("variant", json!(3)),
        ("variant", Value::Null),
        ("status", json!(1)),
        ("status", Value::Null),
    ]
    .into_iter()
    .chain(
        [
            "start", "written", "value", "area", "source", "variant", "status",
        ]
        .into_iter()
        .flat_map(|sort| {
            [json!(false), json!([]), json!({"key":1234})]
                .into_iter()
                .map(move |bad| (sort, bad))
        }),
    ) {
        let req = json!({"ids":[1],"from":0,"to":2040,"sort":sort,"desc":false,
            "after":{"key":bad,"series_id":1,"start_s":0}});
        let message = error(
            &f.app,
            PAGE,
            Some("localhost"),
            Some((JSON, req.to_string())),
            (400, "invalid_request"),
        )
        .await;
        assert!(message.contains("cursor key"), "{sort}: {bad:?}");
    }
    // A JSON integer is also a valid MW number; negative, zero and fractional
    // sort boundaries must use numeric comparison rather than text comparison.
    for key in [json!(-1), json!(0), json!(0.0), json!(0.5), Value::Null] {
        let req = json!({"ids":[1],"from":0,"to":2040,"sort":"value","desc":false,
            "after":{"key":key,"series_id":1,"start_s":0}});
        success(&f.app, PAGE, Some(&req)).await;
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
    let history = json!({"ids":[1],"desc":true});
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
        for (uri, body) in [(PAGE, &page), (CHART, &chart), (HISTORY, &history)] {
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
    for body in [
        json!({"ids":[],"desc":true}),
        json!({"ids":[1],"desc":true,"after":{"key":99,"series_id":1,"start_s":1}}),
        json!({"ids":[1],"desc":true,"after":{"key":"1","series_id":1,"start_s":1}}),
    ] {
        error(app, HISTORY, local, json_body(&body), invalid(400)).await;
    }
    error(
        app,
        HISTORY,
        local,
        Some((JSON, "{".to_owned())),
        invalid(400),
    )
    .await;
    error(app, HISTORY, local, json_body(&json!({})), invalid(422)).await;
    for (sort, key) in [
        ("value", json!(null)),
        ("written", json!(null)),
        ("unit", json!(42)),
        ("status", json!("Missing")),
        ("status", json!("not-a-status")),
        ("latest", json!("2026-01-01")),
    ] {
        let body = json!({"ids":[1],"sort":sort,"desc":true,"after":{"key":key,"series_id":1,"start_s":1}});
        error(app, HISTORY, local, json_body(&body), invalid(400)).await;
    }
    // Day-only filters must never be silently ignored in all-history mode.
    error(
        app,
        HISTORY,
        local,
        json_body(&json!({"ids":[1],"desc":true,"status":"Recorded"})),
        invalid(422),
    )
    .await;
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
        (HISTORY, json_body(&history)),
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
        (HISTORY, false, 405, "method_not_allowed"),
    ] {
        let body = posted.then(|| (JSON, "{}".to_owned()));
        let response = send(&f.app, uri, Some("localhost"), body).await;
        assert_eq!(response.status().as_u16(), status, "{uri}");
        let error = error_body(response).await;
        schema.validate(&error).unwrap();
        assert_eq!(error["code"], code, "{uri}");
    }
}

#[tokio::test]
async fn historical_zone_frames_use_only_aligned_stored_hours_and_approved_sources() {
    use chrono::{DateTime, Utc};
    let f = Fixture::new().await;
    // The repeated Swedish fall-back hour is two distinct UTC intervals.
    let at = "2025-10-26T02:00:00Z"
        .parse::<DateTime<Utc>>()
        .unwrap()
        .timestamp();
    sqlx::raw_sql(
        "INSERT INTO series VALUES
        (3,'generation','zone','SE4','','solar','rebase-entsoe','MW'),
        (4,'generation','zone','SE4','','wind_onshore','rebase-entsoe','MW'),
        (5,'load','zone','SE4','','','rebase-entsoe','MW'),
        (6,'storage_load','zone','SE4','','energy_storage','rebase-entsoe','MW'),
        (7,'physical_flow','border','SE3','SE4','','svk','MW'),
        (8,'physical_flow','border','SE3','SE4','','entsoe','MW'),
        (9,'physical_flow','border','DE_LU','SE4','','entsoe','MW'),
        (10,'physical_flow','border','DK2','SE4','','entsoe','MW'),
        (11,'physical_flow','border','LT','SE4','','entsoe','MW'),
        (12,'physical_flow','border','PL','SE4','','entsoe','MW'),
        (13,'generation','zone','SE4','','unapproved-invented','unapproved','MW'),
        (14,'generation','zone','SE4','','future-only','rebase-entsoe','MW'),
        (15,'settled_generation','zone','SE4','','nuclear','rebase-esett','MW'),
        (16,'generation','zone','DE_50HERTZ','','wind_offshore','entsoe','MW'),
        (17,'generation','zone','NL','','solar','rebase-entsoe','MW'),
        (18,'load','zone','NL','','','rebase-entsoe','MW'),
        (19,'generation','zone','GB','','gas','elexon','MW'),
        (20,'load','zone','GB','','','elexon','MW'),
        (21,'physical_flow','border','BE','GB','','entsoe','MW'),
        (22,'physical_flow','border','DK_1','GB','','entsoe','MW'),
        (23,'physical_flow','border','FR','GB','','entsoe','MW'),
        (24,'physical_flow','border','GB','IE_SEM','','entsoe','MW'),
        (25,'physical_flow','border','GB','NL','','entsoe','MW'),
        (26,'physical_flow','border','GB','NO_2','','entsoe','MW')",
    )
    .execute(&f.db)
    .await
    .unwrap();
    // Seed existing observations directly without a successful production job.
    // Earlier compatible samples must still be readable after a failed live job.
    sqlx::query("INSERT INTO fetches VALUES('production/generation/SE4',?,NULL,1,NULL,NULL)")
        .bind(at + 86400)
        .execute(&f.db)
        .await
        .unwrap();
    async fn row(db: &sqlx::SqlitePool, id: i64, start: i64, end: i64, mw: f64, estimated: bool) {
        sqlx::query("INSERT INTO observations(series_id,start_s,end_s,value,estimated,written_s) VALUES(?,?,?,?,?,?)")
            .bind(id)
            .bind(start)
            .bind(end)
            .bind(mw)
            .bind(estimated)
            .bind(end)
            .execute(db)
            .await
            .unwrap();
    }
    let prev = at - 7200;
    let last = at - 3600;
    for (id, mw) in [
        (3, 40.0),
        (4, 30.0),
        (5, 100.0),
        (6, 0.0),
        (7, 20.0),
        (8, 999.0),
        (9, 2.0),
        (10, 0.0),
        (11, 4.0),
        (12, -1.0),
    ] {
        row(&f.db, id, prev, last, mw, false).await;
    }
    // Four 15-minute intervals give a magnitude of exactly 15; zero and
    // estimated samples must not be deleted or replaced.
    for n in 0..4 {
        row(
            &f.db,
            3,
            last + n * 900,
            last + (n + 1) * 900,
            n as f64 * 10.0,
            n == 0,
        )
        .await;
    }
    row(&f.db, 4, last, last + 1800, 800.0, false).await; // half an hour, not a mean
    row(&f.db, 5, last, at, 100.0, false).await;
    row(&f.db, 6, last, at, 0.0, false).await;
    row(&f.db, 7, last, at, -30.0, false).await; // signed reversal, operator wins
    row(&f.db, 8, last, at, 999.0, false).await;
    row(&f.db, 9, last, at, 0.0, false).await;
    row(&f.db, 10, last, last + 1800, 10.0, false).await; // not full coverage
    row(&f.db, 11, last, at, 4.0, false).await;
    row(&f.db, 13, last, at, 9999.0, false).await;
    row(&f.db, 14, at - 1800, at + 1800, 9999.0, false).await; // spans selection
    row(&f.db, 15, prev, at, 9999.0, false).await; // settlement is not hourly production
    row(&f.db, 16, last, at, 11.0, false).await; // German control area only
    row(&f.db, 17, last, at, 20.0, false).await; // Dutch fallback lacks small plants
    row(&f.db, 18, last, at, 90.0, false).await;
    row(&f.db, 19, last, at, 120.0, false).await;
    row(&f.db, 20, last, at, 120.0, false).await;
    for id in 21..=26 {
        row(&f.db, id, last, at, 0.0, false).await;
    }
    let uri = "/api/v1/live/zone-history?zone=SE4&at=2025-10-26T02%3A00%3A00Z";
    let frame = success(&f.app, uri, None).await;
    assert_eq!(frame["mode"], "private-live-zone-history");
    assert_eq!(frame["zone"], "SE4");
    assert_eq!(frame["at"], "2025-10-26T02:00:00Z");
    let hours = frame["hours"].as_array().unwrap();
    assert_eq!(hours.len(), 24);
    assert_eq!(hours[22]["start"], "2025-10-26T00:00:00Z");
    assert_eq!(hours[23]["start"], "2025-10-26T01:00:00Z");
    assert_eq!(hours[23]["end"], frame["at"]);
    assert_eq!(hours[22]["comparable"], true);
    assert_eq!(hours[23]["comparable"], false);
    assert!(hours[0]["load"].is_null());
    assert!(
        hours[0]["flows"]
            .as_array()
            .unwrap()
            .iter()
            .all(|f| f["mw"].is_null())
    );
    let generation = hours[23]["generation"].as_array().unwrap();
    assert_eq!(
        generation.len(),
        2,
        "unapproved, future, settlement types excluded"
    );
    let solar = generation.iter().find(|r| r["type"] == "solar").unwrap();
    assert_eq!(solar["mw"], 15.0);
    assert_eq!(solar["estimated"], true);
    assert!(solar["source"]["attribution"].is_string());
    let wind = generation
        .iter()
        .find(|r| r["type"] == "wind_onshore")
        .unwrap();
    assert!(wind["mw"].is_null() && wind["source"].is_null());
    assert_eq!(hours[23]["load"]["mw"], 100.0);
    assert_eq!(hours[23]["storage"][0]["mw"], 0.0);
    let flows = hours[23]["flows"].as_array().unwrap();
    assert_eq!(flows.len(), 5);
    let from = |a| flows.iter().find(|r| r["a"] == a).unwrap();
    assert_eq!(from("SE3")["mw"], -30.0);
    assert!(
        from("SE3")["source"]["attribution"]
            .as_str()
            .unwrap()
            .contains("Svenska kraftnät")
    );
    assert_eq!(from("DE_LU")["mw"], 0.0);
    assert!(from("DK2")["mw"].is_null());
    assert!(from("PL")["mw"].is_null());
    let german = success(
        &f.app,
        "/api/v1/live/zone-history?zone=DE_LU&at=2025-10-26T02%3A00%3A00Z",
        None,
    )
    .await;
    let wind = &german["hours"][23]["generation"][0];
    assert_eq!(wind["mw"], 11.0);
    assert_eq!(wind["missing"], json!(["TenneT"]));
    assert_eq!(german["hours"][23]["comparable"], false);
    let dutch = success(
        &f.app,
        "/api/v1/live/zone-history?zone=NL&at=2025-10-26T02%3A00%3A00Z",
        None,
    )
    .await;
    assert_eq!(
        dutch["hours"][23]["generation"][0]["missing"],
        json!(["most small plants"])
    );
    assert_eq!(dutch["hours"][23]["comparable"], false);
    let british = success(
        &f.app,
        "/api/v1/live/zone-history?zone=GB&at=2025-10-26T02%3A00%3A00Z",
        None,
    )
    .await;
    let hour = &british["hours"][23];
    let excluded = json!(["Small plants on local distribution grids"]);
    assert_eq!(hour["generation"][0]["mw"], 120.0);
    assert_eq!(hour["generation"][0]["missing"], excluded);
    assert_eq!(hour["load"]["mw"], 120.0);
    assert_eq!(hour["load"]["missing"], excluded);
    assert!(
        hour["flows"]
            .as_array()
            .unwrap()
            .iter()
            .all(|flow| flow["mw"] == 0.0)
    );
    assert_eq!(hour["missing"].as_array().unwrap().len(), 2);
    assert_eq!(
        hour["comparable"], false,
        "even a numerically balanced and fully aligned transmission-grid hour is not whole-zone coverage"
    );
    // Historical reads are independent of freshness metadata and never write it.
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM fetches")
            .fetch_one(&f.db)
            .await
            .unwrap(),
        2
    );
    sqlx::query(
        "UPDATE observations SET grid_interval_unverified=1 WHERE series_id=3 AND start_s=?",
    )
    .bind(prev)
    .execute(&f.db)
    .await
    .unwrap();
    let uncertain = success(&f.app, uri, None).await;
    assert_eq!(uncertain["hours"][22]["comparable"], false);
    assert!(
        uncertain["hours"][22]["missing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v.as_str().unwrap_or("").contains("Unverified legacy"))
    );
    assert!(
        uncertain["hours"][22]["generation"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["type"] == "solar")
            .unwrap()["mw"]
            .is_null()
    );
    let schema = schema_at(op(uri, "get"), 200, JSON);
    let mut broken = frame.clone();
    broken["hours"].as_array_mut().unwrap().pop();
    assert!(!schema.is_valid(&broken), "exactly 24 hours required");
    for (uri, status, code) in [
        (
            "/api/v1/live/zone-history?zone=ZQ&at=2025-10-26T02%3A00%3A00Z",
            404,
            "unknown_zone",
        ),
        (
            "/api/v1/live/zone-history?zone=SE4&at=2025-10-26T02%3A01%3A00Z",
            400,
            "invalid_request",
        ),
        (
            "/api/v1/live/zone-history?zone=SE4&at=2099-01-01T00%3A00%3A00Z",
            400,
            "invalid_request",
        ),
        (
            "/api/v1/live/zone-history?zone=SE4&at=not-a-date",
            400,
            "invalid_request",
        ),
    ] {
        error(&f.app, uri, Some("localhost"), None, (status, code)).await;
    }
    error(
        &f.app,
        uri,
        Some("example.invalid"),
        None,
        (403, "access_denied"),
    )
    .await;
    error(&f.app, uri, None, None, (403, "access_denied")).await;
}

#[tokio::test]
async fn historical_usual_http_includes_stored_backfills() {
    use chrono::{DateTime, Duration, Utc};
    let f = Fixture::new().await;
    let at = "2025-01-15T13:00:00Z".parse::<DateTime<Utc>>().unwrap();
    let at_s = at.timestamp();
    sqlx::raw_sql(
        "INSERT INTO series VALUES
        (3,'generation','zone','SE4','','solar','rebase-entsoe','MW'),
        (4,'generation','zone','SE4','','wind_onshore','rebase-entsoe','MW'),
        (5,'storage_load','zone','SE4','','solar','rebase-entsoe','MW'),
        (6,'generation','zone','SE4','','solar','unapproved','MW')",
    )
    .execute(&f.db)
    .await
    .unwrap();
    async fn row(db: &sqlx::SqlitePool, id: i64, start: i64, mw: f64, written: i64) {
        sqlx::query("INSERT INTO observations(series_id,start_s,end_s,value,estimated,written_s) VALUES(?,?,?,?,0,?)")
            .bind(id)
            .bind(start)
            .bind(start + 3600)
            .bind(mw)
            .bind(written)
            .execute(db)
            .await
            .unwrap();
    }
    // Both actuals and prior-year comparisons include later imports.
    row(&f.db, 3, at_s - 3600, 100.0, at_s + 900).await;
    row(&f.db, 4, at_s - 3600, 25.0, at_s).await;
    for (year, mw) in [(2024, 0.0), (2023, 20.0), (2022, 1000.0)] {
        let start = format!("{year}-01-01T12:00:00Z")
            .parse::<DateTime<Utc>>()
            .unwrap();
        for day in 0..15 {
            let time = (start + Duration::days(day)).timestamp();
            row(
                &f.db,
                3,
                time,
                mw,
                if year == 2022 { at_s + 1 } else { time + 3600 },
            )
            .await;
            row(&f.db, 4, time, mw, at_s + 1).await;
            row(&f.db, 5, time, 8000.0, time + 3600).await;
            row(&f.db, 6, time, 9000.0, time + 3600).await;
        }
    }
    let frame = success(
        &f.app,
        "/api/v1/live/zone-history?zone=SE4&at=2025-01-15T13%3A00%3A00Z",
        None,
    )
    .await;
    let usual = &frame["usual"];
    assert_eq!(usual["timezone"], "Europe/Stockholm");
    assert_eq!(usual["local_start"], "2025-01-15 13:00 +01:00");
    let types = usual["types"].as_array().unwrap();
    let solar = types.iter().find(|r| r["type"] == "solar").unwrap();
    assert_eq!(
        solar["range"],
        serde_json::json!({"low":0.0,"q25":0.0,"normal":20.0,"q75":1000.0,"high":1000.0,"days":45,"confidence":"established"})
    );
    assert_eq!(solar["days"], 45);
    assert_eq!(solar["seasons"][2]["comparable_days"], 15);
    assert!(solar["source"]["attribution"].is_string());
    let wind = types.iter().find(|r| r["type"] == "wind_onshore").unwrap();
    assert_eq!(wind["range"], solar["range"]);
    assert_eq!(wind["days"], 45);
    assert!(wind["unavailable"].is_null());
    // An entire historical season is retained as raw values, but does not
    // enter Normal's quantiles or contribute to its comparable-day count.
    sqlx::query(
        "UPDATE observations SET grid_interval_unverified=1 WHERE series_id=3 AND value=1000",
    )
    .execute(&f.db)
    .await
    .unwrap();
    let recalculated = success(
        &f.app,
        "/api/v1/live/zone-history?zone=SE4&at=2025-01-15T13%3A00%3A00Z",
        None,
    )
    .await;
    let types = recalculated["usual"]["types"].as_array().unwrap();
    let solar = types.iter().find(|r| r["type"] == "solar").unwrap();
    let wind = types.iter().find(|r| r["type"] == "wind_onshore").unwrap();
    assert_eq!(solar["days"], 30);
    assert_eq!(solar["range"]["high"], 20.0);
    assert_eq!(wind["days"], 45);
    let seen: i64 = sqlx::query_scalar("SELECT count(*) FROM observations WHERE series_id>=3")
        .fetch_one(&f.db)
        .await
        .unwrap();
    assert_eq!(seen, 182);
}
