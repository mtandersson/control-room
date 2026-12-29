//! Single-process SQLite storage. The database is local, never directly exposed
//! as an HTTP/export interface. Ingestion must authorize retention before calling
//! this module; every egress must independently authorize its own use.
use crate::domain::*;
use chrono::{DateTime, Utc};
use sqlx::{
    Connection, Row, Sqlite, SqliteConnection, SqlitePool, Transaction,
    sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions},
};
use std::{path::Path, time::Duration};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum StoreError {
    #[error(transparent)]
    Domain(#[from] DomainError),
    #[error("local database error: {0}")]
    Sql(#[from] sqlx::Error),
    #[error("unsupported database schema version {0}")]
    Schema(i64),
    #[error("source identity conflicts with existing origin or checkpoint")]
    Source,
    #[error("source revision has conflicting content")]
    Revision,
    #[error("unsupported or corrupt stored values")]
    Corrupt,
}
type Result<T> = std::result::Result<T, StoreError>;
type Tx<'a> = Transaction<'a, Sqlite>;

/// One instance per process. Every writer uses the same one-connection pool.
#[derive(Clone)]
pub struct Store {
    writer: SqlitePool,
    readers: SqlitePool,
}
/// Successful exclusive end of the fetched window. Separate streams can track
/// periodic polling and backfill without moving either cursor backwards.
#[derive(Clone)]
pub struct Checkpoint {
    pub provider: Id,
    pub origin: Origin,
    pub stream: Id,
    pub through: DateTime<Utc>,
}
#[derive(Debug)]
pub struct StoredObservation {
    pub local_revision: i64,
    pub observation: Observation,
}

struct SeriesFields<'a> {
    metric: &'static str,
    zone: Option<&'a ZoneId>,
    border: Option<&'a BorderId>,
    direction: Option<&'static str>,
    currency: Option<&'a str>,
}
impl SeriesKey {
    fn fields(&self) -> SeriesFields<'_> {
        let (metric, zone, border, direction, currency) = match &self.metric {
            Metric::ActualPhysicalFlow(b) => ("actual_physical_flow", None, Some(b), None, None),
            Metric::ScheduledExchange(b) => ("scheduled_exchange", None, Some(b), None, None),
            Metric::TransferCapacity { border, direction } => (
                "transfer_capacity",
                None,
                Some(border),
                Some(match direction {
                    Direction::AtoB => "a_to_b",
                    Direction::BtoA => "b_to_a",
                }),
                None,
            ),
            Metric::DayAheadPrice { zone, currency } => (
                "day_ahead_price",
                Some(zone),
                None,
                None,
                Some(currency.as_str()),
            ),
            Metric::DeliveredEnergy(z) => ("delivered_energy", Some(z), None, None, None),
        };
        SeriesFields {
            metric,
            zone,
            border,
            direction,
            currency,
        }
    }
    /// Unambiguous and stable; '|' is not legal in any identifier.
    fn db_id(&self) -> String {
        let f = self.fields();
        format!(
            "{}|{}|{}|{}|{}|{}|{}|{}|{}",
            self.provider.as_str(),
            self.upstream_series.as_str(),
            f.metric,
            f.zone.map_or("", ZoneId::as_str),
            f.border.map_or("", |b| b.a().as_str()),
            f.border.map_or("", |b| b.b().as_str()),
            f.direction.unwrap_or(""),
            f.currency.unwrap_or(""),
            self.resolution_seconds
        )
    }
}
fn origin_str(o: Origin) -> &'static str {
    match o {
        Origin::Synthetic => "synthetic",
        Origin::Provider => "provider",
    }
}
fn quality_str(q: Quality) -> &'static str {
    match q {
        Quality::Reported => "reported",
        Quality::Missing => "missing",
        Quality::Estimated => "estimated",
        Quality::Corrected => "corrected",
        Quality::Preliminary => "preliminary",
    }
}
fn parse_quality(s: &str) -> Result<Quality> {
    match s {
        "reported" => Ok(Quality::Reported),
        "missing" => Ok(Quality::Missing),
        "estimated" => Ok(Quality::Estimated),
        "corrected" => Ok(Quality::Corrected),
        "preliminary" => Ok(Quality::Preliminary),
        _ => Err(StoreError::Corrupt),
    }
}
fn utc_s(t: i64) -> Result<DateTime<Utc>> {
    DateTime::from_timestamp(t, 0).ok_or(StoreError::Corrupt)
}
fn utc_us(t: i64) -> Result<DateTime<Utc>> {
    DateTime::from_timestamp_micros(t).ok_or(StoreError::Corrupt)
}
async fn source(tx: &mut Tx<'_>, id: &Id, origin: Origin) -> Result<()> {
    sqlx::query("INSERT INTO sources(id,origin) VALUES(?,?) ON CONFLICT(id) DO NOTHING")
        .bind(id.as_str())
        .bind(origin_str(origin))
        .execute(&mut **tx)
        .await?;
    let actual: String = sqlx::query_scalar("SELECT origin FROM sources WHERE id=?")
        .bind(id.as_str())
        .fetch_one(&mut **tx)
        .await?;
    if actual != origin_str(origin) {
        return Err(StoreError::Source);
    }
    Ok(())
}
async fn zone(tx: &mut Tx<'_>, id: &ZoneId) -> Result<()> {
    sqlx::query("INSERT INTO zones(id) VALUES(?) ON CONFLICT DO NOTHING")
        .bind(id.as_str())
        .execute(&mut **tx)
        .await?;
    Ok(())
}
impl Store {
    pub async fn open(path: impl AsRef<Path>) -> Result<Self> {
        let options = SqliteConnectOptions::new()
            .filename(path.as_ref())
            .foreign_keys(true)
            .busy_timeout(Duration::from_secs(5));
        let rw = options
            .clone()
            .create_if_missing(true)
            .journal_mode(SqliteJournalMode::Wal);
        let mut connection = SqliteConnection::connect_with(&rw).await?;
        let mut migration = connection.begin().await?;
        let version: i64 = sqlx::query_scalar("PRAGMA user_version")
            .fetch_one(&mut *migration)
            .await?;
        match version {
            0 => {
                sqlx::raw_sql(include_str!("../migrations/0001_domain.sql"))
                    .execute(&mut *migration)
                    .await?;
                sqlx::query("PRAGMA user_version=1")
                    .execute(&mut *migration)
                    .await?;
            }
            1 => (),
            v => return Err(StoreError::Schema(v)),
        }
        migration.commit().await?;
        connection.close().await?;
        let writer = SqlitePoolOptions::new()
            .max_connections(1)
            .connect_with(rw)
            .await?;
        let readers = SqlitePoolOptions::new()
            .max_connections(4)
            .connect_with(options.read_only(true))
            .await?;
        Ok(Self { writer, readers })
    }

    /// Install a date-effective external alias; conflicting overlapping mappings
    /// are rejected. For inactive zones keep the old row rather than renaming it.
    pub async fn map_zone(
        &self,
        provider: &Id,
        origin: Origin,
        alias: &Id,
        zone_id: &ZoneId,
        valid: Interval,
    ) -> Result<()> {
        let mut tx = self.writer.begin().await?;
        source(&mut tx, provider, origin).await?;
        zone(&mut tx, zone_id).await?;
        sqlx::query("INSERT INTO zone_mappings(provider,alias,zone,valid_from,valid_until) SELECT ?,?,?,?,? WHERE NOT EXISTS(SELECT 1 FROM zone_mappings WHERE provider=? AND alias=? AND zone=? AND valid_from=? AND valid_until=?)")
            .bind(provider.as_str()).bind(alias.as_str()).bind(zone_id.as_str()).bind(valid.start().timestamp()).bind(valid.end().timestamp())
            .bind(provider.as_str()).bind(alias.as_str()).bind(zone_id.as_str()).bind(valid.start().timestamp()).bind(valid.end().timestamp())
            .execute(&mut *tx).await?;
        tx.commit().await?;
        Ok(())
    }
    pub async fn resolve_zone(
        &self,
        provider: &Id,
        alias: &Id,
        at: DateTime<Utc>,
    ) -> Result<Option<ZoneId>> {
        let id:Option<String>=sqlx::query_scalar("SELECT zone FROM zone_mappings WHERE provider=? AND alias=? AND valid_from<=? AND valid_until>?")
            .bind(provider.as_str()).bind(alias.as_str()).bind(at.timestamp()).bind(at.timestamp()).fetch_optional(&self.readers).await?;
        Ok(id.map(ZoneId::new).transpose()?)
    }

    /// All samples and the monotonic checkpoint are committed together. Empty
    /// batches advance only upon a caller-confirmed successful empty fetch.
    pub async fn ingest(
        &self,
        checkpoint: &Checkpoint,
        observations: &[Observation],
    ) -> Result<usize> {
        if checkpoint.through.timestamp_subsec_nanos() != 0 {
            return Err(DomainError::Interval.into());
        }
        let mut tx = self.writer.begin().await?;
        source(&mut tx, &checkpoint.provider, checkpoint.origin).await?;
        let mut inserted = 0;
        for o in observations {
            o.validate()?;
            if o.series.provider != checkpoint.provider || o.provenance.origin != checkpoint.origin
            {
                return Err(StoreError::Source);
            }
            inserted += usize::from(insert(&mut tx, o).await?);
        }
        sqlx::query("INSERT INTO ingest_state(provider,stream,through_s) VALUES(?,?,?) ON CONFLICT(provider,stream) DO UPDATE SET through_s=MAX(through_s,excluded.through_s)")
            .bind(checkpoint.provider.as_str()).bind(checkpoint.stream.as_str()).bind(checkpoint.through.timestamp()).execute(&mut *tx).await?;
        tx.commit().await?;
        Ok(inserted)
    }
    pub async fn checkpoint(&self, provider: &Id, stream: &Id) -> Result<Option<DateTime<Utc>>> {
        sqlx::query_scalar("SELECT through_s FROM ingest_state WHERE provider=? AND stream=?")
            .bind(provider.as_str())
            .bind(stream.as_str())
            .fetch_optional(&self.readers)
            .await?
            .map(utc_s)
            .transpose()
    }
    /// Latest known observation for this delivery instant, optionally restricted to
    /// the specified knowledge time. No matching row is not a measured zero.
    pub async fn at(
        &self,
        key: &SeriesKey,
        at: DateTime<Utc>,
        as_of: Option<DateTime<Utc>>,
    ) -> Result<Option<StoredObservation>> {
        let now = Utc::now();
        let known_us = as_of.unwrap_or(now).min(now).timestamp_micros();
        let delivery = at.timestamp();
        // Native resolution is constant for a SeriesKey. Its lower bound avoids
        // scanning old intervals, including for delivery times in gaps.
        let row = sqlx::query(
            "SELECT o.*, s.origin FROM observations o
             JOIN series k ON k.id=o.series_id JOIN sources s ON s.id=k.provider
             WHERE o.series_id=? AND o.start_s>? AND o.start_s<=? AND o.end_s>?
               AND o.seen_us<=? AND (o.published_us IS NULL OR o.published_us<=?)
             ORDER BY o.source_revision DESC, o.published_us DESC, o.seen_us DESC, o.local_revision DESC
             LIMIT 1",
        )
        .bind(key.db_id())
        .bind(delivery - i64::from(key.resolution_seconds.get()))
        .bind(delivery).bind(delivery).bind(known_us).bind(known_us)
        .fetch_optional(&self.readers).await?;
        let Some(r) = row else { return Ok(None) };
        let value: Option<i64> = r.try_get("value_milli")?;
        let quantity = value.map(|v| match key.metric {
            Metric::DayAheadPrice { .. } => Quantity::PriceMilliPerMwh(v),
            Metric::DeliveredEnergy(_) => Quantity::EnergyMilliMwh(v),
            _ => Quantity::PowerMilliMw(v),
        });
        let o = Observation {
            series: key.clone(),
            interval: Interval::new(utc_s(r.try_get("start_s")?)?, utc_s(r.try_get("end_s")?)?)?,
            quantity,
            quality: parse_quality(r.try_get("quality")?)?,
            provenance: Provenance {
                origin: match r.try_get::<&str, _>("origin")? {
                    "synthetic" => Origin::Synthetic,
                    "provider" => Origin::Provider,
                    _ => return Err(StoreError::Corrupt),
                },
                adapter_version: Id::new(r.try_get::<String, _>("adapter_version")?)?,
                rights_version: Id::new(r.try_get::<String, _>("rights_version")?)?,
                source_revision: r.try_get("source_revision")?,
                first_seen: utc_us(r.try_get("seen_us")?)?,
                published_at: r
                    .try_get::<Option<i64>, _>("published_us")?
                    .map(utc_us)
                    .transpose()?,
            },
        };
        o.validate()?;
        Ok(Some(StoredObservation {
            local_revision: r.try_get("local_revision")?,
            observation: o,
        }))
    }
    pub async fn close(self) {
        self.readers.close().await;
        self.writer.close().await
    }
}
async fn insert(tx: &mut Tx<'_>, o: &Observation) -> Result<bool> {
    let s = &o.series;
    let f = s.fields();
    let id = s.db_id();
    if let Some(z) = f.zone {
        zone(tx, z).await?
    }
    if let Some(b) = f.border {
        zone(tx, b.a()).await?;
        zone(tx, b.b()).await?;
        sqlx::query("INSERT INTO borders(a,b) VALUES(?,?) ON CONFLICT DO NOTHING")
            .bind(b.a().as_str())
            .bind(b.b().as_str())
            .execute(&mut **tx)
            .await?;
    }
    sqlx::query("INSERT INTO series(id,provider,upstream_series,metric,zone,a,b,direction,currency,resolution_seconds) VALUES(?,?,?,?,?,?,?,?,?,?) ON CONFLICT(id) DO NOTHING")
        .bind(&id).bind(s.provider.as_str()).bind(s.upstream_series.as_str()).bind(f.metric).bind(f.zone.map(ZoneId::as_str))
        .bind(f.border.map(|b|b.a().as_str())).bind(f.border.map(|b|b.b().as_str())).bind(f.direction).bind(f.currency)
        .bind(i64::from(s.resolution_seconds.get())).execute(&mut **tx).await?;
    let p = &o.provenance;
    let start = o.interval.start().timestamp();
    let end = o.interval.end().timestamp();
    let published = p.published_at.map(|t| t.timestamp_micros());
    let rev = p.source_revision.map(i64::from);
    let qty = o.quantity.map(Quantity::scaled);
    let qual = quality_str(o.quality);
    // A native series cannot contain two different, overlapping delivery intervals.
    let overlap: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM observations WHERE series_id=?
         AND start_s>? AND start_s<? AND end_s>? AND start_s!=?)",
    )
    .bind(&id)
    .bind(start - i64::from(s.resolution_seconds.get()))
    .bind(end)
    .bind(start)
    .bind(start)
    .fetch_one(&mut **tx)
    .await?;
    if overlap {
        return Err(DomainError::Interval.into());
    }
    // When upstream gives no source time/revision, only the most recent content
    // can identify a repeated poll. A→B→A may legitimately occur. Tagged old
    // revisions, however, remain idempotent even when replayed after a correction.
    if rev.is_none() && published.is_some() {
        let duplicate: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM observations WHERE series_id=? AND start_s=?
             AND source_revision IS NULL AND published_us IS ? AND value_milli IS ?
             AND quality=? AND adapter_version=? AND rights_version=?)",
        )
        .bind(&id)
        .bind(start)
        .bind(published)
        .bind(qty)
        .bind(qual)
        .bind(p.adapter_version.as_str())
        .bind(p.rights_version.as_str())
        .fetch_one(&mut **tx)
        .await?;
        if duplicate {
            return Ok(false);
        }
    }
    let old = if rev.is_some() || published.is_some() {
        // A replay of an older normalization or rights policy must find that
        // exact version even when a newer row is already present. Equal tags
        // under different versions are distinct local revisions.
        sqlx::query(
            "SELECT value_milli,quality,published_us,source_revision,adapter_version,rights_version
             FROM observations WHERE series_id=? AND start_s=? AND source_revision IS ?
               AND (? IS NOT NULL OR published_us IS ?)
               AND adapter_version=? AND rights_version=?
             ORDER BY local_revision DESC LIMIT 1",
        )
        .bind(&id)
        .bind(start)
        .bind(rev)
        .bind(rev)
        .bind(published)
        .bind(p.adapter_version.as_str())
        .bind(p.rights_version.as_str())
        .fetch_optional(&mut **tx)
        .await?
    } else {
        sqlx::query(
            "SELECT value_milli,quality,published_us,source_revision,adapter_version,rights_version
             FROM observations WHERE series_id=? AND start_s=? ORDER BY local_revision DESC LIMIT 1",
        )
        .bind(&id).bind(start).fetch_optional(&mut **tx).await?
    };
    if let Some(r) = old {
        let same_version = r.try_get::<&str, _>("adapter_version")? == p.adapter_version.as_str()
            && r.try_get::<&str, _>("rights_version")? == p.rights_version.as_str();
        let same_value = r.try_get::<Option<i64>, _>("value_milli")? == qty
            && r.try_get::<&str, _>("quality")? == qual;
        let same_pub = r.try_get::<Option<i64>, _>("published_us")? == published;
        let same_rev = r.try_get::<Option<i64>, _>("source_revision")? == rev;
        if same_version && same_value && same_rev && same_pub {
            return Ok(false);
        }
        if rev.is_some() && same_rev && same_version {
            return Err(StoreError::Revision);
        }
    }
    sqlx::query("INSERT INTO observations(series_id,start_s,end_s,value_milli,quality,published_us,seen_us,source_revision,adapter_version,rights_version) VALUES(?,?,?,?,?,?,?,?,?,?)")
        .bind(&id).bind(start).bind(end).bind(qty).bind(qual).bind(published).bind(p.first_seen.timestamp_micros()).bind(rev)
        .bind(p.adapter_version.as_str()).bind(p.rights_version.as_str()).execute(&mut **tx).await?;
    Ok(true)
}
