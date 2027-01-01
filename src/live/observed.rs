//! Credible measured directional peaks, not the physical limits of a border.
use crate::rights::{
    Credit, Operation, PRIVATE_LIVE_EUROPE_SCOPE, PRIVATE_LIVE_SCOPE, RightsKey, Viewer,
    private_live_registry,
};
use chrono::{DateTime, Utc};
use serde::Serialize;

/// Corroborated historical power magnitudes for the two directions of one border.
/// These are measured references, not technical ratings.
#[derive(Clone, Copy, Default, Serialize)]
#[cfg_attr(test, derive(utoipa::ToSchema))]
pub(super) struct ObservedPeak {
    /// Largest corroborated positive a → b observation, in MW.
    #[cfg_attr(test, schema(required = true))]
    pub a_to_b: Option<PeakReference>,
    /// Largest corroborated negative b → a observation's magnitude, in MW.
    #[cfg_attr(test, schema(required = true))]
    pub b_to_a: Option<PeakReference>,
}

/// The winning measured observation and the separate interval that corroborates it.
#[derive(Clone, Copy, Serialize)]
#[cfg_attr(test, derive(utoipa::ToSchema))]
pub(super) struct PeakReference {
    /// Magnitude in MW.
    pub mw: f64,
    /// Attribution and terms of the one publisher supporting both intervals.
    pub source: Credit,
    /// Beginning of the observed peak interval.
    pub at: DateTime<Utc>,
    /// Beginning of its distinct corroborating interval.
    pub corroborated_at: DateTime<Utc>,
}

fn credit(source: &str) -> Option<Credit> {
    [PRIVATE_LIVE_EUROPE_SCOPE, PRIVATE_LIVE_SCOPE]
        .into_iter()
        .find_map(|scope| {
            private_live_registry()
                .authorize(
                    RightsKey {
                        provider: source,
                        series: "physical-flow",
                        scope,
                    },
                    &Viewer::local_owner(),
                    Operation::DerivativeApi,
                    |credit| credit,
                )
                .ok()
        })
}

// Only the three highest readings of one direction from one publisher:
// the highest needs an independent interval within 20% of its magnitude.
// If the highest is isolated, the second may be backed by the third.
// Otherwise leave the reference unknown rather than invent a limit.
// This is deliberately a heuristic for a plausible recorded peak, not a
// statistical guarantee against multiple bad measurements.
fn corroborated(magnitudes: &[f64]) -> Option<f64> {
    magnitudes.windows(2).find_map(|pair| {
        let (large, small) = (pair[0], pair[1]);
        (large.is_finite() && small.is_finite() && large > 0.0 && small >= large * 0.8)
            .then_some(large)
    })
}

pub(super) async fn of(
    conn: &mut sqlx::SqliteConnection,
    a: &str,
    b: &str,
    cutoff: DateTime<Utc>,
) -> Result<(ObservedPeak, Vec<Credit>), sqlx::Error> {
    let series = sqlx::query_as::<_, (i64, String)>(
        "SELECT id,source FROM series WHERE measure='physical_flow' AND area_kind='border'
         AND area=? AND to_area=? AND variant='' AND unit='MW'",
    )
    .bind(a)
    .bind(b)
    .fetch_all(&mut *conn)
    .await?;
    let mut peak = ObservedPeak::default();

    for (id, source) in series {
        let Some(credit) = credit(&source) else {
            continue;
        };
        for (reference, sql, sign) in [
            (
                &mut peak.a_to_b,
                "SELECT value,start_s FROM observations WHERE series_id=? AND estimated=0 AND grid_interval_unverified=0 AND value<>0 AND value>0 AND end_s<=? ORDER BY value DESC LIMIT 3",
                1.0,
            ),
            (
                &mut peak.b_to_a,
                "SELECT value,start_s FROM observations WHERE series_id=? AND estimated=0 AND grid_interval_unverified=0 AND value<>0 AND value<0 AND end_s<=? ORDER BY value ASC LIMIT 3",
                -1.0,
            ),
        ] {
            let values = sqlx::query_as::<_, (f64, i64)>(sql)
                .bind(id)
                .bind(cutoff.timestamp())
                .fetch_all(&mut *conn)
                .await?;
            let magnitudes: Vec<_> = values.iter().map(|(mw, _)| sign * mw).collect();
            if let Some(value) =
                corroborated(&magnitudes).filter(|mw| reference.is_none_or(|old| *mw > old.mw))
                && let Some(i) = magnitudes.iter().position(|&mw| mw == value)
                && let (Some(at), Some(corroborated_at)) = (
                    DateTime::from_timestamp(values[i].1, 0),
                    DateTime::from_timestamp(values[i + 1].1, 0),
                )
            {
                *reference = Some(PeakReference {
                    mw: value,
                    source: credit,
                    at,
                    corroborated_at,
                });
            }
        }
    }

    let mut used = Vec::new();
    for reference in [peak.a_to_b, peak.b_to_a].into_iter().flatten() {
        if !used.contains(&reference.source) {
            used.push(reference.source);
        }
    }
    Ok((peak, used))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn corroboration_rejects_lone_and_isolated_peaks() {
        assert_eq!(corroborated(&[]), None);
        assert_eq!(corroborated(&[100.]), None);
        assert_eq!(corroborated(&[120., 100.]), Some(120.));
        assert_eq!(corroborated(&[5000., 120., 100.]), Some(120.));
        assert_eq!(corroborated(&[5000., 120., 20.]), None);
        assert_eq!(corroborated(&[100., 100.]), Some(100.));
    }
    #[tokio::test]
    async fn stored_directional_peaks_exclude_future_estimates_wrong_units_and_denied_sources() {
        let store = crate::store::Store::in_memory().await.unwrap();
        sqlx::raw_sql(
            "INSERT INTO series VALUES(1,'physical_flow','border','A','B','','entsoe','MW'),
             (2,'physical_flow','border','A','B','','rebase-entsoe','MW'),
             (3,'physical_flow','border','A','B','','entsoe','kW'),
             (4,'physical_flow','border','A','B','','denied','MW');
             INSERT INTO observations(series_id,start_s,end_s,value,estimated,written_s) VALUES
             (1,0,10,100,0,0),(1,10,20,110,0,0),(1,20,30,99999,0,0),
             (1,30,40,-180,0,0),(1,40,50,-200,0,0),(1,50,60,-5000,1,0),
             (1,60,70,-700,0,0),(1,70,80,-720,0,0),
             (2,0,10,75,0,0),(2,10,20,80,0,0),(2,20,30,-300,0,0),(2,80,90,600,0,0),(2,90,100,650,0,0),
             (3,0,10,5000,0,0),(3,10,20,5000,0,0),
             (4,0,10,9000,0,0),(4,10,20,9000,0,0);",
        )
        .execute(store.reader_pool())
        .await
        .unwrap();
        sqlx::raw_sql("INSERT INTO observations(series_id,start_s,end_s,value,estimated,written_s,grid_interval_unverified) VALUES(2,30,40,1200,0,0,1),(2,40,50,1300,0,0,1),(2,50,60,-1600,0,0,1),(2,60,70,-1700,0,0,1);")
            .execute(store.reader_pool()).await.unwrap();
        let mut tx = store.reader_pool().begin().await.unwrap();
        let at = |s| DateTime::from_timestamp(s, 0).unwrap();
        let (peak, credits) = of(&mut tx, "A", "B", at(60)).await.unwrap();
        assert_eq!(peak.a_to_b.map(|p| p.mw), Some(110.));
        assert_eq!(peak.b_to_a.map(|p| p.mw), Some(200.));
        assert_eq!(credits, vec![credit("entsoe").unwrap()]);
        let forward = peak.a_to_b.unwrap();
        assert_eq!(forward.source, credit("entsoe").unwrap());
        assert_eq!(forward.at, at(10));
        assert_eq!(forward.corroborated_at, at(0));
        let (peak, _) = of(&mut tx, "A", "B", at(15)).await.unwrap();
        assert!(peak.a_to_b.is_none());
        assert!(peak.b_to_a.is_none());
        let (peak, _) = of(&mut tx, "A", "B", at(80)).await.unwrap();
        assert_eq!(peak.b_to_a.map(|p| p.mw), Some(720.));
        let (peak, credits) = of(&mut tx, "A", "B", at(100)).await.unwrap();
        assert_eq!(peak.a_to_b.map(|p| p.mw), Some(650.));
        assert_eq!(
            peak.a_to_b.unwrap().source,
            credit("rebase-entsoe").unwrap()
        );
        assert_eq!(peak.b_to_a.unwrap().source, credit("entsoe").unwrap());
        assert_eq!(credits.len(), 2);
    }
}
