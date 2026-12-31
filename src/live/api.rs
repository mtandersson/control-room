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
