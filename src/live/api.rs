//! The answers' types as the page sees them. `frontend/src/dashboard/api.ts` is
//! generated from the structs that are serialized, and this test fails when it
//! is out of date. `just types` writes it again.
use super::{changes, europe, explorer, mix, power, sweden, trend, usual};
use crate::places::Zone;
use std::collections::BTreeMap;
use ts_rs::{Config, TS, TypeVisitor};

const PATH: &str = "frontend/src/dashboard/api.ts";
/// Set to write the file instead of comparing it.
const WRITE: &str = "CONTROL_ROOM_WRITE_TYPES";
const HEAD: &str = "\
// The types of the server's answers, generated from the Rust code by `just types`.
// Do not edit: change the struct in src/ instead.
";

struct Types {
    config: Config,
    /// Per name, so that the order in the file is stable.
    found: BTreeMap<String, String>,
}
impl TypeVisitor for Types {
    fn visit<T: TS + 'static + ?Sized>(&mut self) {
        // Only what is declared in this crate has a file.
        if T::output_path().is_none() {
            return;
        }
        let docs = T::docs().unwrap_or_default();
        let declared = format!("{docs}export {}", T::decl(&self.config));
        let name = T::ident(&self.config);
        if let Some(earlier) = self.found.get(&name) {
            assert_eq!(*earlier, declared, "two types are named {name}");
            return;
        }
        self.found.insert(name, declared);
        T::visit_dependencies(self);
    }
}

fn generated() -> String {
    let mut types = Types {
        // The integers are far below what a number holds exactly.
        config: Config::new().with_large_int("number"),
        found: BTreeMap::new(),
    };
    types.visit::<Zone>();
    types.visit::<europe::Snapshot>();
    types.visit::<sweden::Snapshot>();
    types.visit::<changes::Changed>();
    types.visit::<power::Production>();
    types.visit::<power::Frequency>();
    types.visit::<usual::Body>();
    types.visit::<mix::Body>();
    types.visit::<trend::Body>();
    types.visit::<explorer::Series>();
    types.visit::<explorer::Summary>();
    types.visit::<explorer::Page>();
    let declared: Vec<String> = types.found.into_values().collect();
    format!("{HEAD}\n{}\n", declared.join("\n\n"))
}

#[test]
fn the_page_has_the_types_of_the_answers() {
    let generated = generated();
    if std::env::var_os(WRITE).is_some() {
        std::fs::write(PATH, &generated).unwrap();
    }
    let kept = std::fs::read_to_string(PATH).unwrap_or_default();
    assert!(
        kept == generated,
        "{PATH} is out of date: run `just types` and commit it"
    );
}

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
