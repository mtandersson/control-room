//! The deterministic OpenAPI contract generated from the HTTP handlers.
use super::{changes, europe, explorer, mix, power, sweden, trend, usual};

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

pub(super) fn cursor_key() -> RefOr<Schema> {
    OneOfBuilder::new()
        .item(ObjectBuilder::new().schema_type(Type::Number))
        .item(ObjectBuilder::new().schema_type(Type::String))
        .item(ObjectBuilder::new().schema_type(Type::Null))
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
