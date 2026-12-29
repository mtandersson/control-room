use chrono::DateTime;
use control_room::{
    domain::{Id, Origin, Quality, Quantity},
    history::pilot_flow_catalog,
    sources::{energinet, flow::ReadContext, pilot::Pilot, svk},
};
use serde_json::json;

#[test]
fn parser_cli_and_http_share_canonical_pilot_keys() {
    let catalog = pilot_flow_catalog();
    assert_eq!(catalog.len(), Pilot::ALL.len());
    let ctx = ReadContext {
        first_seen: DateTime::from_timestamp(1_800_000_000, 0).unwrap(),
        rights_version: Id::new("invented-policy").unwrap(),
        origin: Origin::Synthetic,
    };
    let start = "2025-01-03T11:00:00";
    for (pilot, bytes, quality) in [
        (
            Pilot::SvkSe3Se4,
            json!({"success":true,"result":{"resource_id":svk::RESOURCE_ID,"records":[
                {"from_bidding_zone":"SE4","to_bidding_zone":"SE3","start_time_utc":start,"power_unit":"MW","power":3.25}
            ]}}),
            Quality::Reported,
        ),
        (
            Pilot::SvkDk2Se4,
            json!({"success":true,"result":{"resource_id":svk::RESOURCE_ID,"records":[
                {"from_bidding_zone":"SE4","to_bidding_zone":"DK2","start_time_utc":start,"power_unit":"MW","power":3.25}
            ]}}),
            Quality::Reported,
        ),
        (
            Pilot::EnerginetDk2Se4,
            json!({"dataset":energinet::DATASET,"records":[
                {"Minutes5UTC":start,"PriceArea":"DK2","ExchangeSweden":3.25}
            ]}),
            Quality::Preliminary,
        ),
    ] {
        let bytes = serde_json::to_vec(&bytes).unwrap();
        let mut rows = match pilot {
            Pilot::EnerginetDk2Se4 => energinet::parse_dk2_page(&bytes, &ctx),
            _ => svk::parse_page(&bytes, &ctx),
        }
        .unwrap();
        let row = rows.pop().unwrap();
        assert!(rows.is_empty());
        assert_eq!(Pilot::from_id(pilot.id()), Some(pilot));
        let published = catalog
            .iter()
            .find(|row| row.id.as_str() == pilot.id())
            .unwrap();
        assert_eq!(published.key, pilot.key());
        let mut expected = published.key.clone();
        expected.provider = Id::new(format!("synthetic:{}", expected.provider.as_str())).unwrap();
        assert_eq!(row.series, expected);
        assert_eq!(row.quality, quality);
        // Every fixture flows from lexical zone b to a, hence negative.
        assert_eq!(row.quantity, Some(Quantity::PowerMilliMw(-3250)));
    }
    assert!(Pilot::from_id("not-a-pilot").is_none());
}
