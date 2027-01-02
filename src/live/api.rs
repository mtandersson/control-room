//! The deterministic OpenAPI contract generated from the HTTP handlers.
use super::{
    changes, coverage, europe, explorer, history, link_normal, mix, power, price_chart, sweden,
    trend, usual,
};

// Schema generation is a developer/test facility, not a network route. It needs
// neither a running server nor a database, credentials, or provider requests.
const OPENAPI: &str = "docs/api/openapi.json";
use utoipa::openapi::{
    OpenApi, RefOr,
    schema::{ObjectBuilder, OneOfBuilder, Schema, Type},
};
macro_rules! mode_schema {
    ($name:ident, $value:literal) => {
        pub(super) fn $name() -> RefOr<Schema> {
            ObjectBuilder::new()
                .schema_type(Type::String)
                .enum_values(Some([$value]))
                .description(Some("Names the kind of answer. Always the same."))
                .into()
        }
    };
}
mode_schema!(private_live, "private-live");
mode_schema!(private_live_europe, "private-live-europe");
mode_schema!(private_live_production, "private-live-production");
mode_schema!(private_live_frequency, "private-live-frequency");
mode_schema!(private_live_mix, "private-live-mix");
mode_schema!(private_live_trend, "private-live-trend");
mode_schema!(private_live_usual, "private-live-usual");
mode_schema!(private_live_zone_history, "private-live-zone-history");

pub(super) fn cursor_key() -> RefOr<Schema> {
    OneOfBuilder::new()
        .item(ObjectBuilder::new().schema_type(Type::Number))
        .item(ObjectBuilder::new().schema_type(Type::String))
        .item(ObjectBuilder::new().schema_type(Type::Null))
        .description(Some("What the last row was ordered by: integer Unix seconds for start/written, a number for value, or text for area/source/variant/status. Null only for missing value or written time. The key must match the selected sort."))
        .into()
}

fn specification() -> OpenApi {
    let mut spec = crate::http::openapi();
    for module in [
        crate::basemap::openapi(),
        changes::openapi(),
        europe::openapi(),
        sweden::openapi(),
        power::openapi(),
        usual::openapi(),
        mix::openapi(),
        trend::openapi(),
        explorer::openapi(),
        history::openapi(),
        link_normal::openapi(),
        price_chart::openapi(),
        coverage::openapi(),
    ] {
        // Merge silently keeps the first schema name; reject accidental aliases.
        if let (Some(existing), Some(incoming)) = (&spec.components, &module.components) {
            for (name, schema) in &incoming.schemas {
                if let Some(prior) = existing.schemas.get(name) {
                    assert_eq!(
                        serde_json::to_value(prior).unwrap(),
                        serde_json::to_value(schema).unwrap(),
                        "two OpenAPI types share the name {name}"
                    );
                }
            }
        }
        spec.merge(module);
    }
    spec.info.title = "Control Room API".into();
    // The version describes the /api/v1 wire contract, not the application
    // release. Change it deliberately when the contract evolves; ordinary
    // Cargo release-version bumps must not change the generated document.
    spec.info.version = "1.0.0".into();
    spec.info.description = Some("Versioned HTTP contract. Live observations are private and subject to existing source rights and access checks. Missing or unavailable readings are not zero. SSE events indicate which data to refresh. Health checks, map archives and frontend assets are outside this contract.".into());
    spec.info.contact = None;
    spec
}

fn generated_openapi() -> String {
    format!(
        "{}\n",
        serde_json::to_string_pretty(&specification()).unwrap()
    )
}

/// Adds to `missing` the fields below the schema that nothing is said of.
fn undescribed(at: &str, schema: &serde_json::Value, missing: &mut Vec<String>) {
    for (name, field) in schema["properties"].as_object().into_iter().flatten() {
        let at = format!("{at}.{name}");
        // Of a nullable type, the description is with the type.
        let mut said =
            std::iter::once(field).chain(field["oneOf"].as_array().into_iter().flatten());
        if !said.any(|s| s["description"].is_string()) {
            missing.push(at.clone());
        }
        undescribed(&at, field, missing);
    }
    for part in schema["allOf"].as_array().into_iter().flatten() {
        undescribed(at, part, missing);
    }
}

#[test]
fn everything_is_described() {
    let spec = serde_json::to_value(specification()).unwrap();
    let mut missing = Vec::new();
    for (path, item) in spec["paths"].as_object().unwrap() {
        for (method, operation) in item.as_object().unwrap() {
            let at = format!("{method} {path}");
            for text in ["summary", "description"] {
                if !operation[text].is_string() {
                    missing.push(format!("{at}: {text}"));
                }
            }
            for parameter in operation["parameters"].as_array().into_iter().flatten() {
                if !parameter["description"].is_string() {
                    missing.push(format!("{at}: {}", parameter["name"]));
                }
            }
        }
    }
    for (name, schema) in spec["components"]["schemas"].as_object().unwrap() {
        if !schema["description"].is_string() {
            missing.push(name.clone());
        }
        undescribed(name, schema, &mut missing);
    }
    assert!(missing.is_empty(), "add doc comments for {missing:#?}");
}

#[test]
#[ignore = "Explicitly regenerates the checked-in OpenAPI contract"]
fn export_openapi() {
    std::fs::create_dir_all("docs/api").unwrap();
    std::fs::write(OPENAPI, generated_openapi()).unwrap();
}

#[test]
fn openapi_is_up_to_date() {
    assert_eq!(
        std::fs::read_to_string(OPENAPI).unwrap_or_default(),
        generated_openapi(),
        "{OPENAPI} is out of date; regenerate the contract"
    );
}
