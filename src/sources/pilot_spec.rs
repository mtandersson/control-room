//! The three reviewed pilot identities. This is a data-contract catalog, not
//! an entitlement: provider rights remain independently reviewed and scoped.

use crate::domain::{BorderId, Id, Metric, Quality, SeriesKey, ZoneId};
use std::num::NonZeroU32;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Pilot {
    SvkSe3Se4,
    SvkDk2Se4,
    EnerginetDk2Se4,
}

pub(super) struct Spec {
    pub id: &'static str,
    pub provider: &'static str,
    pub series: &'static str,
    pub a: &'static str,
    pub b: &'static str,
    pub seconds: u32,
    pub quality: Quality,
}

impl Pilot {
    pub const ALL: [Self; 3] = [Self::SvkSe3Se4, Self::SvkDk2Se4, Self::EnerginetDk2Se4];

    pub(super) const fn spec(self) -> Spec {
        match self {
            Self::SvkSe3Se4 => Spec {
                id: "svk-se3-se4",
                provider: "svk",
                series: "net-cross-border-physical-flows",
                a: "SE3",
                b: "SE4",
                seconds: 900,
                quality: Quality::Reported,
            },
            Self::SvkDk2Se4 => Spec {
                id: "svk-dk2-se4",
                provider: "svk",
                series: "net-cross-border-physical-flows",
                a: "DK2",
                b: "SE4",
                seconds: 900,
                quality: Quality::Reported,
            },
            Self::EnerginetDk2Se4 => Spec {
                id: "energinet-dk2-se4",
                provider: "energinet",
                series: "electricity-prodex-5-min-realtime-exchange-sweden",
                a: "DK2",
                b: "SE4",
                seconds: 300,
                quality: Quality::Preliminary,
            },
        }
    }

    /// Stable operator-facing and HTTP catalog identifier (not an upstream URL).
    pub const fn id(self) -> &'static str {
        self.spec().id
    }

    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|pilot| pilot.id() == id)
    }

    pub fn key(self) -> SeriesKey {
        let s = self.spec();
        SeriesKey {
            provider: Id::new(s.provider).expect("static provider"),
            upstream_series: Id::new(s.series).expect("static series"),
            metric: Metric::ActualPhysicalFlow(
                BorderId::new(ZoneId::new(s.a).unwrap(), ZoneId::new(s.b).unwrap()).unwrap(),
            ),
            resolution_seconds: NonZeroU32::new(s.seconds).unwrap(),
        }
    }

    /// Match only this source's explicitly reviewed bidding-zone spellings.
    /// A reciprocal row belongs to the same canonical border, not a new series.
    pub(super) fn svk_border(from: &str, to: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|pilot| {
            let s = pilot.spec();
            s.provider == "svk" && ((from, to) == (s.a, s.b) || (from, to) == (s.b, s.a))
        })
    }
}
