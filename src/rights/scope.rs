use crate::domain::{Direction, Metric, SeriesKey};

/// Collision-free exact scope for a reviewed upstream series. The metric tag,
/// geography, native interval and, where applicable, currency/direction all
/// matter. Domain identifiers cannot contain the separator `|`.
pub fn series_scope(key: &SeriesKey) -> String {
    let metric_scope = match &key.metric {
        Metric::ActualPhysicalFlow(border) => format!(
            "physical-flow|{}|{}",
            border.a().as_str(),
            border.b().as_str()
        ),
        Metric::ActualNamedLinkFlow(link) => format!(
            "physical-named-link|{}|{}|{}|{}",
            link.id().as_str(),
            link.border().a().as_str(),
            link.border().b().as_str(),
            link.measurement_end().as_str(),
        ),
        Metric::ScheduledExchange(border) => format!(
            "scheduled-exchange|{}|{}",
            border.a().as_str(),
            border.b().as_str()
        ),
        Metric::TransferCapacity { border, direction } => format!(
            "transfer-capacity|{}|{}|{}",
            border.a().as_str(),
            border.b().as_str(),
            match direction {
                Direction::AtoB => "a-to-b",
                Direction::BtoA => "b-to-a",
            }
        ),
        Metric::DayAheadPrice { zone, currency } => {
            format!("day-ahead-price|{}|{}", zone.as_str(), currency.as_str())
        }
        Metric::DeliveredEnergy(z) => format!("delivered-energy|{}", z.as_str()),
    };
    format!("{metric_scope}|{}s", key.resolution_seconds)
}
