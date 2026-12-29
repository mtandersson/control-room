//! Single-process SQLite storage. The database is local, never directly exposed
//! as an HTTP/export interface. Provider data is denied unless reviewed exact
//! series rights cover its acquisition, retention and intended output.
//! Synthetic writes are private trusted generators only, never HTTP inputs.
use crate::documented_gaps::{DocumentedGap, GapNotice};
use crate::domain::*;
use crate::rights::{Credit, Operation, Registry, RightsKey, Viewer, series_scope};
use chrono::{DateTime, Utc};
use sqlx::{
    Connection, Row, Sqlite, SqliteConnection, SqlitePool, Transaction,
    sqlite::{SqliteConnectOptions, SqlitePoolOptions},
};
use std::{fmt, path::Path, time::Duration};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum StoreError {
    #[error(transparent)]
    Domain(#[from] DomainError),
    #[error("local database error")]
    Sql,
    #[error("unsupported database schema version {0}")]
    Schema(i64),
    #[error("source identity conflicts with existing origin or checkpoint")]
    Source,
    #[error("source revision has conflicting content")]
    Revision,
    #[error("unsupported or corrupt stored values")]
    Corrupt,
    #[error("unavailable")]
    Unavailable,
    #[error("incomplete or non-contiguous scheduled delivery window")]
    Coverage,
    #[error("local database unavailable")]
    Database,
    #[error("read-only storage")]
    ReadOnly,
}
// Do not retain database diagnostic strings: a driver error can contain
// filenames, SQL values, or upstream identifiers. The category is sufficient
// at callers and safe even when the error is Debug-printed or chained.
impl From<sqlx::Error> for StoreError {
    fn from(_: sqlx::Error) -> Self {
        Self::Sql
    }
}
type Result<T> = std::result::Result<T, StoreError>;
type Tx<'a> = Transaction<'a, Sqlite>;

/// One instance per process. Every writer uses the same one-connection pool.
#[derive(Clone)]
pub struct Store {
    writer: Option<SqlitePool>,
    readers: SqlitePool,
    schema_version: i64,
    registry: Registry<'static>,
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
/// Separate scheduled coverage cursors from advisory one-off import cursors.
/// A caller cannot reuse a manual stream name to advance a scheduled cursor.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ProviderPurpose {
    OneOff,
    Scheduled,
}
impl ProviderPurpose {
    fn tag(self) -> &'static str {
        match self {
            Self::OneOff => "manual",
            Self::Scheduled => "scheduled",
        }
    }
}
pub struct StoredObservation {
    pub local_revision: i64,
    pub observation: Observation,
    /// A reviewed provider attribution. None for independently generated demo data.
    /// Must accompany every provider observation shown or exported.
    pub credit: Option<Credit>,
}

impl fmt::Debug for StoredObservation {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.debug_struct("StoredObservation")
            .finish_non_exhaustive()
    }
}

/// Documentary absence, not an observation. Historical values remain separate.
#[derive(Clone, Copy, Debug)]
pub struct StoredDocumentedGap {
    pub disposition: DocumentedGap,
    pub recorded_at: DateTime<Utc>,
}

struct SeriesFields<'a> {
    metric: &'static str,
    zone: Option<&'a ZoneId>,
    border: Option<&'a BorderId>,
    direction: Option<&'static str>,
    currency: Option<&'a str>,
    named_link: Option<&'a NamedLink>,
}
impl SeriesKey {
    fn fields(&self) -> SeriesFields<'_> {
        let (metric, zone, border, direction, currency) = match &self.metric {
            Metric::ActualPhysicalFlow(b) => ("actual_physical_flow", None, Some(b), None, None),
            Metric::ActualNamedLinkFlow(link) => (
                "actual_physical_flow",
                None,
                Some(link.border()),
                None,
                None,
            ),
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
            named_link: match &self.metric {
                Metric::ActualNamedLinkFlow(link) => Some(link),
                _ => None,
            },
        }
    }
    /// Unambiguous and stable; '|' is not legal in any identifier.
    fn db_id(&self) -> String {
        let f = self.fields();
        let base = format!(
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
        );
        match f.named_link {
            // Legacy IDs are preserved verbatim. Separator is impossible in Id.
            Some(link) => format!(
                "{base}|named-link|{}|{}",
                link.id().as_str(),
                link.measurement_end().as_str()
            ),
            None => base,
        }
    }
    fn is_named_link(&self) -> bool {
        matches!(&self.metric, Metric::ActualNamedLinkFlow(_))
    }
}
// IDs are convenient indexes, not proof that the row's stored source/metric
// matches the typed authorized key. Match each separately persisted field.
const EXACT_SERIES: &str = "k.id=? AND k.provider=? AND k.upstream_series=? AND k.metric=? AND k.zone IS ? AND k.a IS ? AND k.b IS ? AND k.direction IS ? AND k.currency IS ? AND k.resolution_seconds=?";
fn exact_series(version: i64) -> String {
    if version >= 3 {
        format!("{EXACT_SERIES} AND k.named_link IS ? AND k.measurement_end IS ?")
    } else {
        EXACT_SERIES.to_owned()
    }
}
fn bind_series<'a>(
    query: sqlx::query::Query<'a, Sqlite, sqlx::sqlite::SqliteArguments<'a>>,
    key: &'a SeriesKey,
    version: i64,
) -> sqlx::query::Query<'a, Sqlite, sqlx::sqlite::SqliteArguments<'a>> {
    let f = key.fields();
    let query = query
        .bind(key.db_id())
        .bind(key.provider.as_str())
        .bind(key.upstream_series.as_str())
        .bind(f.metric)
        .bind(f.zone.map(ZoneId::as_str))
        .bind(f.border.map(|b| b.a().as_str()))
        .bind(f.border.map(|b| b.b().as_str()))
        .bind(f.direction)
        .bind(f.currency)
        .bind(i64::from(key.resolution_seconds.get()));
    if version >= 3 {
        query
            .bind(f.named_link.map(|link| link.id().as_str()))
            .bind(f.named_link.map(|link| link.measurement_end().as_str()))
    } else {
        query
    }
}

async fn validate_planned_identities(
    connection: &mut SqliteConnection,
    planned: &[SeriesKey],
    require_all: bool,
    version: i64,
) -> Result<()> {
    for key in planned {
        let exact = exact_series(version);
        let sql = format!(
            "SELECT CASE WHEN ({exact} AND s.origin='provider') THEN 1 ELSE 0 END AS exact
            FROM series k LEFT JOIN sources s ON s.id=k.provider WHERE k.id=?"
        );
        let row = bind_series(sqlx::query(&sql), key, version)
            .bind(key.db_id())
            .fetch_optional(&mut *connection)
            .await?;
        let exact = row.map(|r| r.try_get::<i64, _>("exact")).transpose()?;
        if exact == Some(0) || (require_all && exact.is_none()) {
            return Err(StoreError::Corrupt);
        }
    }
    Ok(())
}

fn synthetic_provider(provider: &Id) -> bool {
    provider
        .as_str()
        .strip_prefix("synthetic:")
        .is_some_and(|suffix| !suffix.is_empty())
}

/// Neither '!' nor '|' may occur in domain IDs. '!' separates complete,
/// already collision-free series keys, including metric, resolution, currency.
fn planned_stream(stream: &Id, purpose: ProviderPurpose, planned: &[SeriesKey]) -> String {
    let mut keys: Vec<String> = planned.iter().map(SeriesKey::db_id).collect();
    keys.sort_unstable();
    keys.dedup();
    format!("{}!{}!{}", purpose.tag(), stream.as_str(), keys.join("!"))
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
    if synthetic_provider(id) != (origin == Origin::Synthetic) {
        return Err(StoreError::Unavailable);
    }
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
const MIGRATION_V1: &str = include_str!("../migrations/0001_domain.sql");
const MIGRATION_V2: &str = include_str!("../migrations/0002_documented_gaps.sql");
const MIGRATION_V3: &str = include_str!("../migrations/0003_named_links.sql");
const LATEST_SCHEMA: i64 = 3;

async fn schema_objects(
    connection: &mut SqliteConnection,
) -> Result<Vec<(String, String, Option<String>)>> {
    Ok(sqlx::query_as(
        "SELECT type,name,sql FROM sqlite_schema WHERE name NOT GLOB 'sqlite_*' ORDER BY type,name",
    )
    .fetch_all(connection)
    .await?)
}

pub(crate) struct SchemaSignature {
    version: i64,
    objects: Vec<(String, String, Option<String>)>,
}

/// Derive the expected schema from the migration exclusively in memory.
pub(crate) async fn expected_schema(version: i64) -> Result<SchemaSignature> {
    if !(1..=LATEST_SCHEMA).contains(&version) {
        return Err(StoreError::Schema(version));
    }
    let mut reference =
        SqliteConnection::connect_with(&SqliteConnectOptions::new().in_memory(true)).await?;
    sqlx::raw_sql(MIGRATION_V1).execute(&mut reference).await?;
    if version >= 2 {
        sqlx::raw_sql(MIGRATION_V2).execute(&mut reference).await?;
    }
    if version >= 3 {
        sqlx::raw_sql(MIGRATION_V3).execute(&mut reference).await?;
    }
    let objects = schema_objects(&mut reference).await?;
    reference.close().await?;
    Ok(SchemaSignature { version, objects })
}

/// Validate the app schema, not merely an easily-colliding SQLite user_version.
/// Additional unknown schema objects (including triggers) are not accepted.
pub(crate) async fn validate_schema_against(
    connection: &mut SqliteConnection,
    expected: &SchemaSignature,
) -> Result<()> {
    let version: i64 = sqlx::query_scalar("PRAGMA user_version")
        .fetch_one(&mut *connection)
        .await?;
    if version != expected.version {
        return Err(StoreError::Schema(version));
    }
    if schema_objects(&mut *connection).await? != expected.objects {
        return Err(StoreError::Corrupt);
    }
    Ok(())
}

pub(crate) async fn validate_known_schema(
    connection: &mut SqliteConnection,
    expected_v1: &SchemaSignature,
    expected_v2: &SchemaSignature,
    expected_v3: &SchemaSignature,
) -> Result<i64> {
    let version: i64 = sqlx::query_scalar("PRAGMA user_version")
        .fetch_one(&mut *connection)
        .await?;
    let expected = match version {
        1 => expected_v1,
        2 => expected_v2,
        3 => expected_v3,
        _ => return Err(StoreError::Schema(version)),
    };
    validate_schema_against(connection, expected).await?;
    Ok(version)
}

fn writer_pool_options(schema: std::sync::Arc<SchemaSignature>) -> SqlitePoolOptions {
    SqlitePoolOptions::new()
        .max_connections(1)
        .acquire_timeout(Duration::from_secs(5))
        .after_connect(move |connection, _| {
            let schema = schema.clone();
            Box::pin(async move {
                validate_schema_against(connection, &schema)
                    .await
                    .map_err(|_| {
                        sqlx::Error::Protocol("unrecognized Control Room schema".into())
                    })?;
                let journal: String = sqlx::query_scalar("PRAGMA journal_mode=WAL")
                    .fetch_one(connection)
                    .await?;
                if journal != "wal" {
                    return Err(sqlx::Error::Protocol("WAL unavailable".into()));
                }
                Ok(())
            })
        })
}

pub(crate) fn reader_pool_options(schema: std::sync::Arc<SchemaSignature>) -> SqlitePoolOptions {
    SqlitePoolOptions::new()
        .max_connections(4)
        .acquire_timeout(Duration::from_secs(5))
        .after_connect(move |connection, _| {
            let schema = schema.clone();
            Box::pin(async move {
                validate_schema_against(connection, &schema)
                    .await
                    .map_err(|_| sqlx::Error::Protocol("unrecognized Control Room schema".into()))
            })
        })
}

impl Store {
    /// Default-closed to all provider observations and provider metadata.
    pub async fn open(path: impl AsRef<Path>) -> Result<Self> {
        Self::open_with_registry(path, Registry::default()).await
    }

    /// Server-owned reviewed grants. No request parameter or config flag may
    /// be converted to a grant. Only anonymous/public rights are usable until
    /// genuine entitlement-checked authentication is implemented.
    pub async fn open_with_registry(
        path: impl AsRef<Path>,
        registry: Registry<'static>,
    ) -> Result<Self> {
        let path = path.as_ref();
        // Atomic create-new reserves only genuinely new files. Existing files,
        // including empty/uninitialized SQLite databases, must pass a read-only
        // validation BEFORE WAL or migration is ever requested.
        let mut create = std::fs::OpenOptions::new();
        create.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            create.mode(0o600);
        }
        let created = match create.open(path) {
            Ok(file) => {
                drop(file);
                true
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => false,
            Err(_) => return Err(StoreError::Database),
        };
        let expected_v1 = expected_schema(1).await?;
        let expected_v2 = expected_schema(2).await?;
        let expected = std::sync::Arc::new(expected_schema(LATEST_SCHEMA).await?);
        let options = SqliteConnectOptions::new()
            .filename(path)
            .create_if_missing(false)
            .foreign_keys(true)
            .busy_timeout(Duration::from_secs(5))
            .pragma("trusted_schema", "OFF");
        if !created {
            let ro = options.clone().read_only(true).pragma("query_only", "ON");
            let mut probe = SqliteConnection::connect_with(&ro).await?;
            validate_known_schema(&mut probe, &expected_v1, &expected_v2, &expected).await?;
            probe.close().await?;
        }
        // Revalidate on the actual writer before changing journal mode as well,
        // in case the configured path changed between probe and writer open.
        let mut connection = SqliteConnection::connect_with(&options).await?;
        if created {
            let version: i64 = sqlx::query_scalar("PRAGMA user_version")
                .fetch_one(&mut connection)
                .await?;
            if version != 0 || !schema_objects(&mut connection).await?.is_empty() {
                return Err(StoreError::Corrupt);
            }
            let mut migration = connection.begin().await?;
            sqlx::raw_sql(MIGRATION_V1).execute(&mut *migration).await?;
            sqlx::raw_sql(MIGRATION_V2).execute(&mut *migration).await?;
            sqlx::raw_sql(MIGRATION_V3).execute(&mut *migration).await?;
            sqlx::query("PRAGMA user_version=3")
                .execute(&mut *migration)
                .await?;
            migration.commit().await?;
        } else if validate_known_schema(&mut connection, &expected_v1, &expected_v2, &expected)
            .await?
            < LATEST_SCHEMA
        {
            let mut migration = connection.begin().await?;
            // Revalidate the actual schema in the upgrading transaction. Only
            // additive migrations; no old series or cursor identity rewrites.
            let version =
                validate_known_schema(&mut migration, &expected_v1, &expected_v2, &expected)
                    .await?;
            if version == 1 {
                sqlx::raw_sql(MIGRATION_V2).execute(&mut *migration).await?;
            }
            if version < 3 {
                sqlx::raw_sql(MIGRATION_V3).execute(&mut *migration).await?;
            }
            sqlx::query("PRAGMA user_version=3")
                .execute(&mut *migration)
                .await?;
            migration.commit().await?;
        }
        validate_schema_against(&mut connection, &expected).await?;
        connection.close().await?;
        // Connections can be replaced during the pool's life. Check each
        // actual connection before requesting WAL, not only the startup probe.
        let writer = writer_pool_options(expected.clone())
            .connect_with(options.clone())
            .await?;
        let readers = reader_pool_options(expected)
            .connect_with(options.read_only(true).pragma("query_only", "ON"))
            .await?;
        Ok(Self {
            writer: Some(writer),
            readers,
            schema_version: LATEST_SCHEMA,
            registry,
        })
    }

    /// Dedicated reader for an existing initialized database. Reuse exactly
    /// the same audit schema validator and per-connection READONLY pool setup,
    /// never initialize, migrate, change journal mode or open a writer.
    pub async fn open_read_only_with_registry(
        path: impl AsRef<Path>,
        registry: Registry<'static>,
    ) -> Result<Self> {
        let options = SqliteConnectOptions::new()
            .filename(path.as_ref())
            .create_if_missing(false)
            .read_only(true)
            .foreign_keys(true)
            .busy_timeout(Duration::from_secs(5))
            .pragma("query_only", "ON")
            .pragma("trusted_schema", "OFF");
        let expected_v1 = expected_schema(1).await?;
        let expected_v2 = expected_schema(2).await?;
        let expected_v3 = expected_schema(3).await?;
        let mut probe = SqliteConnection::connect_with(&options).await?;
        let schema_version =
            validate_known_schema(&mut probe, &expected_v1, &expected_v2, &expected_v3).await?;
        probe.close().await?;
        let expected = std::sync::Arc::new(match schema_version {
            1 => expected_v1,
            2 => expected_v2,
            _ => expected_v3,
        });
        let readers = reader_pool_options(expected).connect_with(options).await?;
        Ok(Self {
            writer: None,
            readers,
            schema_version,
            registry,
        })
    }
    fn writer(&self) -> Result<&SqlitePool> {
        self.writer.as_ref().ok_or(StoreError::ReadOnly)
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
        // Provider alias metadata has no exact series scope here. Keep closed
        // until real adapter mappings can be installed under a reviewed grant.
        if origin != Origin::Synthetic || !synthetic_provider(provider) {
            return Err(StoreError::Unavailable);
        }
        let mut tx = self.writer()?.begin().await?;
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
        if !synthetic_provider(provider) {
            return Ok(None);
        }
        let id:Option<String>=sqlx::query_scalar("SELECT zone FROM zone_mappings WHERE provider=? AND alias=? AND valid_from<=? AND valid_until>? AND provider IN (SELECT id FROM sources WHERE origin='synthetic')")
            .bind(provider.as_str()).bind(alias.as_str()).bind(at.timestamp()).bind(at.timestamp()).fetch_optional(&self.readers).await?;
        Ok(id.map(ZoneId::new).transpose()?)
    }

    fn provider_credit(&self, key: &SeriesKey, operation: Operation) -> Option<Credit> {
        if self.schema_version < 3 && key.is_named_link() {
            return None;
        }
        let scope = series_scope(key);
        self.registry
            .authorize(
                RightsKey {
                    provider: key.provider.as_str(),
                    series: key.upstream_series.as_str(),
                    scope: &scope,
                },
                &Viewer::anonymous(),
                operation,
                |credit| credit,
            )
            .ok()
    }

    fn provider_permitted(&self, key: &SeriesKey, operation: Operation) -> bool {
        self.provider_credit(key, operation).is_some()
    }

    /// Check every planned upstream series before a network request. This is
    /// also required for empty fetches. Ingestion and retention are separate.
    pub fn authorize_fetch(&self, provider: &Id, planned: &[SeriesKey]) -> Result<()> {
        if synthetic_provider(provider)
            || planned.is_empty()
            || planned.iter().any(|key| {
                &key.provider != provider
                    || !self.provider_permitted(key, Operation::Ingest)
                    || !self.provider_permitted(key, Operation::Retain)
            })
        {
            return Err(StoreError::Unavailable);
        }
        Ok(())
    }

    /// Preflight for any provider transport that intends to retain observations.
    /// A matching grant is not enough on a reader-only Store: fail before the
    /// caller makes a network request. `authorize_fetch` remains the pure
    /// exact-plan grant check for internal read-only checkpoint access.
    pub fn authorize_import(&self, provider: &Id, planned: &[SeriesKey]) -> Result<()> {
        self.writer()?;
        self.authorize_fetch(provider, planned)
    }

    /// Internal deterministic generators only. Provider adapters cannot use
    /// this path; the explicit planned-series gate is required for real data.
    pub async fn ingest(
        &self,
        checkpoint: &Checkpoint,
        observations: &[Observation],
    ) -> Result<usize> {
        if checkpoint.origin != Origin::Synthetic || !synthetic_provider(&checkpoint.provider) {
            return Err(StoreError::Unavailable);
        }
        self.ingest_batch(checkpoint, observations, None, &[]).await
    }

    /// The caller supplies the exact successful bounded window, including any
    /// deliberate overlap. Rights, native grid, full scheduled coverage, and
    /// contiguous cursor movement are all enforced at the database boundary.
    pub async fn ingest_provider_window(
        &self,
        checkpoint: &Checkpoint,
        purpose: ProviderPurpose,
        planned: &[SeriesKey],
        window: Interval,
        observations: &[Observation],
    ) -> Result<usize> {
        self.ingest_provider_window_with_gaps(
            checkpoint,
            purpose,
            planned,
            window,
            observations,
            &[],
        )
        .await
    }

    /// The caller explicitly supplies typed, reviewed source omissions only after
    /// a successful authorized provider response. Omitted periods remain unknown
    /// unless represented here. No fabricated observation can advance coverage.
    pub async fn ingest_provider_window_with_gaps(
        &self,
        checkpoint: &Checkpoint,
        purpose: ProviderPurpose,
        planned: &[SeriesKey],
        window: Interval,
        observations: &[Observation],
        documented: &[DocumentedGap],
    ) -> Result<usize> {
        if checkpoint.origin != Origin::Provider {
            return Err(StoreError::Unavailable);
        }
        self.authorize_import(&checkpoint.provider, planned)?;
        if checkpoint.through != window.end()
            || planned
                .iter()
                .any(|key| !window.is_aligned(key.resolution_seconds))
        {
            return Err(DomainError::Interval.into());
        }
        let mut distinct: std::collections::HashMap<
            String,
            std::collections::HashMap<i64, &Observation>,
        > = std::collections::HashMap::new();
        for o in observations {
            o.validate()?;
            if o.series.provider != checkpoint.provider
                || o.provenance.origin != Origin::Provider
                || !planned.contains(&o.series)
            {
                return Err(StoreError::Unavailable);
            }
            if o.interval.start() < window.start() || o.interval.end() > window.end() {
                return Err(DomainError::Interval.into());
            }
            let rows = distinct.entry(o.series.db_id()).or_default();
            if let Some(old) = rows.insert(o.interval.start().timestamp(), o)
                && purpose == ProviderPurpose::Scheduled
                && old != o
            {
                return Err(StoreError::Revision);
            }
        }
        let mut gaps = Vec::new();
        let mut seen_gaps = std::collections::HashSet::new();
        if !documented.is_empty() && purpose != ProviderPurpose::Scheduled {
            return Err(StoreError::Coverage);
        }
        for &gap in documented {
            let key = planned
                .iter()
                .find(|key| gap.covers(key))
                .ok_or(StoreError::Coverage)?;
            let key_id = key.db_id();
            let interval = gap.interval();
            let start = interval.start().timestamp();
            if interval.start() < window.start()
                || interval.end() > window.end()
                || distinct
                    .get(&key_id)
                    .is_some_and(|rows| rows.contains_key(&start))
                || !seen_gaps.insert((key_id, start))
            {
                return Err(StoreError::Coverage);
            }
            gaps.push((key, gap));
        }
        if purpose == ProviderPurpose::Scheduled {
            for key in planned {
                let expected = window.seconds() / i64::from(key.resolution_seconds.get());
                let key_id = key.db_id();
                let observed = distinct.get(&key_id).map_or(0, |rows| rows.len());
                let acknowledged = gaps.iter().filter(|(k, _)| *k == key).count();
                if i64::try_from(observed + acknowledged).ok() != Some(expected) {
                    return Err(StoreError::Coverage);
                }
            }
        }
        self.ingest_batch(
            checkpoint,
            observations,
            Some((purpose, planned, window)),
            &gaps,
        )
        .await
    }

    /// All samples and the monotonic checkpoint are committed together.
    async fn ingest_batch(
        &self,
        checkpoint: &Checkpoint,
        observations: &[Observation],
        plan: Option<(ProviderPurpose, &[SeriesKey], Interval)>,
        documented: &[(&SeriesKey, DocumentedGap)],
    ) -> Result<usize> {
        if checkpoint.through.timestamp_subsec_nanos() != 0 {
            return Err(DomainError::Interval.into());
        }
        let mut tx = self.writer()?.begin().await?;
        source(&mut tx, &checkpoint.provider, checkpoint.origin).await?;
        let stream = match plan {
            Some((purpose, keys, _)) => planned_stream(&checkpoint.stream, purpose, keys),
            None => checkpoint.stream.as_str().to_owned(),
        };
        // Checking the current cursor inside the same writer transaction is
        // essential: concurrent fetches cannot leap over a failed window.
        if let Some((ProviderPurpose::Scheduled, keys, window)) = plan {
            let through: Option<i64> = sqlx::query_scalar(
                "SELECT through_s FROM ingest_state WHERE provider=? AND stream=?",
            )
            .bind(checkpoint.provider.as_str())
            .bind(&stream)
            .fetch_optional(&mut *tx)
            .await?;
            if let Some(through) = through {
                validate_planned_identities(&mut tx, keys, true, self.schema_version).await?;
                if keys
                    .iter()
                    .any(|key| through.rem_euclid(i64::from(key.resolution_seconds.get())) != 0)
                {
                    return Err(StoreError::Corrupt);
                }
                if window.start().timestamp() > through {
                    return Err(StoreError::Coverage);
                }
            }
        }
        let mut inserted = 0;
        for o in observations {
            o.validate()?;
            if o.series.provider != checkpoint.provider || o.provenance.origin != checkpoint.origin
            {
                return Err(StoreError::Source);
            }
            inserted += usize::from(insert(&mut tx, o).await?);
        }
        for &(key, gap) in documented {
            insert_documented_gap(&mut tx, key, gap).await?;
        }
        sqlx::query("INSERT INTO ingest_state(provider,stream,through_s) VALUES(?,?,?) ON CONFLICT(provider,stream) DO UPDATE SET through_s=MAX(through_s,excluded.through_s)")
            .bind(checkpoint.provider.as_str()).bind(stream).bind(checkpoint.through.timestamp()).execute(&mut *tx).await?;
        if let Some((_, keys, _)) = plan {
            self.authorize_fetch(&checkpoint.provider, keys)?
        }
        tx.commit().await?;
        Ok(inserted)
    }
    pub async fn checkpoint(&self, provider: &Id, stream: &Id) -> Result<Option<DateTime<Utc>>> {
        if !synthetic_provider(provider) {
            return Ok(None);
        }
        sqlx::query_scalar("SELECT through_s FROM ingest_state WHERE provider=? AND stream=? AND provider IN (SELECT id FROM sources WHERE origin='synthetic')")
            .bind(provider.as_str())
            .bind(stream.as_str())
            .fetch_optional(&self.readers)
            .await?
            .map(utc_s)
            .transpose()
    }
    /// Internal scheduler cursor only; requires rights for all planned keys.
    /// No cursor belongs in public metadata. Re-check after the DB read too.
    pub async fn provider_checkpoint(
        &self,
        provider: &Id,
        stream: &Id,
        purpose: ProviderPurpose,
        planned: &[SeriesKey],
    ) -> Result<Option<DateTime<Utc>>> {
        self.authorize_fetch(provider, planned)?;
        // A cursor and its plan must be checked in one consistent read.
        // An existing scheduled cursor without every exact planned series
        // is corruption, not permission to skip ahead past missing data.
        let mut tx = self.readers.begin().await?;
        let result=sqlx::query_scalar("SELECT through_s FROM ingest_state WHERE provider=? AND stream=? AND provider IN (SELECT id FROM sources WHERE origin='provider')")
            .bind(provider.as_str()).bind(planned_stream(stream,purpose,planned)).fetch_optional(&mut *tx).await?
            .map(utc_s).transpose()?;
        validate_planned_identities(
            &mut tx,
            planned,
            purpose == ProviderPurpose::Scheduled && result.is_some(),
            self.schema_version,
        )
        .await?;
        tx.commit().await?;
        self.authorize_fetch(provider, planned)?;
        if result.is_some_and(|t| {
            planned.iter().any(|key| {
                t.timestamp()
                    .rem_euclid(i64::from(key.resolution_seconds.get()))
                    != 0
            })
        }) {
            return Err(StoreError::Corrupt);
        }
        Ok(result)
    }

    fn provider_read_credit(&self, key: &SeriesKey) -> Option<Credit> {
        self.provider_credit(key, Operation::Retain)?;
        self.provider_credit(key, Operation::ReadApi)
    }

    /// Latest known observation for this delivery instant, optionally restricted to
    /// the specified knowledge time. No matching row is not a measured zero.
    pub async fn at(
        &self,
        key: &SeriesKey,
        at: DateTime<Utc>,
        as_of: Option<DateTime<Utc>>,
    ) -> Result<Option<StoredObservation>> {
        // All browser/API-readable raw values require display AND export.
        // Leave denied rows indistinguishable from absent rows.
        if self.schema_version < 3 && key.is_named_link() {
            return Ok(None);
        }
        let synthetic_allowed = synthetic_provider(&key.provider);
        let provider_allowed = !synthetic_allowed && self.provider_read_credit(key).is_some();
        let now = Utc::now();
        let known_us = as_of.unwrap_or(now).min(now).timestamp_micros();
        let delivery = at.timestamp();
        // Native resolution is constant for a SeriesKey. Its lower bound avoids
        // scanning old intervals, including for delivery times in gaps.
        let exact = exact_series(self.schema_version);
        let sql=format!(
            "SELECT o.*, s.origin FROM observations o
             JOIN series k ON k.id=o.series_id JOIN sources s ON s.id=k.provider
             WHERE {exact} AND o.start_s>? AND o.start_s<=? AND o.end_s>?
               AND ((s.origin='synthetic' AND ?) OR (s.origin='provider' AND ?))
               AND o.seen_us<=? AND (o.published_us IS NULL OR o.published_us<=?)
             ORDER BY o.source_revision DESC, o.published_us DESC, o.seen_us DESC, o.local_revision DESC
             LIMIT 1"
        );
        let row = bind_series(sqlx::query(&sql), key, self.schema_version)
            .bind(delivery - i64::from(key.resolution_seconds.get()))
            .bind(delivery)
            .bind(delivery)
            .bind(synthetic_allowed)
            .bind(provider_allowed)
            .bind(known_us)
            .bind(known_us)
            .fetch_optional(&self.readers)
            .await?;
        let Some(r) = row else { return Ok(None) };
        let credit = if r.try_get::<&str, _>("origin")? == "provider" {
            let Some(credit) = self.provider_read_credit(key) else {
                return Ok(None);
            };
            Some(credit)
        } else {
            None
        };
        Ok(Some(decode_observation(key, r, credit)?))
    }

    /// The persisted HTTP catalog can expose only currently approved provider keys.
    /// No access to synthetic storage through this path.
    pub(crate) fn public_read_credit(&self, key: &SeriesKey) -> Option<Credit> {
        if synthetic_provider(&key.provider) {
            return None;
        }
        self.provider_read_credit(key)
    }

    /// Read a bounded aligned page of native delivery intervals in one SQL read.
    /// The optional return distinguishes a denied key from an authorized empty
    /// result to the catalog, without exposing restricted data. Callers must
    /// independently check policy again before publishing metadata or values.
    pub(crate) async fn public_history(
        &self,
        key: &SeriesKey,
        from: DateTime<Utc>,
        to: DateTime<Utc>,
        as_of: DateTime<Utc>,
    ) -> Result<Option<Vec<StoredObservation>>> {
        if self.public_read_credit(key).is_none() {
            return Ok(None);
        }
        let resolution = i64::from(key.resolution_seconds.get());
        if to <= from
            || (to - from).num_seconds() > resolution * 576
            || [from, to].iter().any(|t| {
                t.timestamp_subsec_nanos() != 0 || t.timestamp().rem_euclid(resolution) != 0
            })
        {
            return Err(DomainError::Interval.into());
        }
        let known_us = as_of.min(Utc::now()).timestamp_micros();
        let exact = exact_series(self.schema_version);
        let sql=format!(
            "SELECT o.* FROM (
                SELECT o.*, s.origin, ROW_NUMBER() OVER (
                    PARTITION BY start_s,end_s
                    ORDER BY source_revision DESC,published_us DESC,seen_us DESC,local_revision DESC
                ) AS rank
                FROM series k JOIN sources s ON s.id=k.provider JOIN observations o ON o.series_id=k.id
                WHERE {exact} AND s.origin='provider'
                  AND start_s>? AND start_s<? AND end_s>?
                  AND seen_us<=? AND (published_us IS NULL OR published_us<=?)
             ) o WHERE o.rank=1 ORDER BY o.start_s LIMIT 577"
        );
        let rows = bind_series(sqlx::query(&sql), key, self.schema_version)
            .bind(from.timestamp() - resolution)
            .bind(to.timestamp())
            .bind(from.timestamp())
            .bind(known_us)
            .bind(known_us)
            .fetch_all(&self.readers)
            .await?;
        let Some(credit) = self.public_read_credit(key) else {
            return Ok(None);
        };
        if rows.len() > 576 {
            return Err(StoreError::Corrupt);
        }
        let mut result = Vec::with_capacity(rows.len());
        for r in rows {
            let item = decode_observation(key, r, Some(credit))?;
            let start = item.observation.interval.start().timestamp();
            // The configured pilot adapters supply aligned intervals. Do not
            // silently discard or shift an unexpected persisted interval.
            if start.rem_euclid(resolution) != 0 {
                return Err(StoreError::Corrupt);
            }
            result.push(item);
        }
        Ok(Some(result))
    }

    /// Earliest/latest retained delivery boundaries for an authorized, exact
    /// persisted identity. Bounds include explicit missing samples; they do
    /// not imply continuous coverage or values in every reported interval.
    pub(crate) async fn public_coverage(
        &self,
        key: &SeriesKey,
        as_of: DateTime<Utc>,
    ) -> Result<Option<(Option<DateTime<Utc>>, Option<DateTime<Utc>>)>> {
        if self.public_read_credit(key).is_none() {
            return Ok(None);
        }
        let known = as_of.min(Utc::now()).timestamp_micros();
        let exact = exact_series(self.schema_version);
        let sql = format!(
            "SELECT
                (SELECT start_s FROM observations WHERE series_id=k.id
                 AND end_s-start_s=k.resolution_seconds AND start_s%k.resolution_seconds=0
                 AND seen_us<=? AND (published_us IS NULL OR published_us<=?)
                 ORDER BY start_s ASC LIMIT 1) AS earliest,
                (SELECT end_s FROM observations WHERE series_id=k.id
                 AND end_s-start_s=k.resolution_seconds AND start_s%k.resolution_seconds=0
                 AND seen_us<=? AND (published_us IS NULL OR published_us<=?)
                 ORDER BY start_s DESC LIMIT 1) AS latest
             FROM series k JOIN sources s ON s.id=k.provider
             WHERE {exact} AND s.origin='provider'"
        );
        let q = sqlx::query(&sql)
            .bind(known)
            .bind(known)
            .bind(known)
            .bind(known);
        let row = bind_series(q, key, self.schema_version)
            .fetch_optional(&self.readers)
            .await?;
        if self.public_read_credit(key).is_none() {
            return Ok(None);
        }
        let Some(row) = row else {
            return Ok(Some((None, None)));
        };
        let earliest = row
            .try_get::<Option<i64>, _>("earliest")?
            .map(utc_s)
            .transpose()?;
        let latest = row
            .try_get::<Option<i64>, _>("latest")?
            .map(utc_s)
            .transpose()?;
        Ok(Some((earliest, latest)))
    }

    /// Bounded rights-gated documented gaps, separate from observations.
    /// A later visible actual observation always supersedes the disposition.
    pub(crate) async fn public_documented_gaps(
        &self,
        key: &SeriesKey,
        from: DateTime<Utc>,
        to: DateTime<Utc>,
        as_of: DateTime<Utc>,
    ) -> Result<Option<Vec<StoredDocumentedGap>>> {
        if self.public_read_credit(key).is_none() {
            return Ok(None);
        }
        let resolution = i64::from(key.resolution_seconds.get());
        if to <= from
            || (to - from).num_seconds() > resolution * 576
            || [from, to].iter().any(|t| {
                t.timestamp_subsec_nanos() != 0 || t.timestamp().rem_euclid(resolution) != 0
            })
        {
            return Err(DomainError::Interval.into());
        }
        // A valid V1 read-only database has no documented gaps table.
        // Do not migrate it in the reader or infer historical gap dispositions.
        if self.schema_version == 1 {
            return Ok(Some(Vec::new()));
        }
        let known = as_of.min(Utc::now()).timestamp_micros();
        let exact = exact_series(self.schema_version);
        let sql = format!(
            "SELECT g.* FROM documented_gaps g
            JOIN series k ON k.id=g.series_id JOIN sources s ON s.id=k.provider
            WHERE {exact} AND s.origin='provider' AND g.start_s>=? AND g.end_s<=?
              AND g.recorded_us<=? AND NOT EXISTS (
                 SELECT 1 FROM observations o WHERE o.series_id=g.series_id
                   AND o.start_s=g.start_s AND o.end_s=g.end_s
                   AND o.seen_us<=? AND (o.published_us IS NULL OR o.published_us<=?)
              ) ORDER BY g.start_s LIMIT 577"
        );
        let rows = bind_series(sqlx::query(&sql), key, self.schema_version)
            .bind(from.timestamp())
            .bind(to.timestamp())
            .bind(known)
            .bind(known)
            .bind(known)
            .fetch_all(&self.readers)
            .await?;
        if self.public_read_credit(key).is_none() {
            return Ok(None);
        }
        if rows.len() > 576 {
            return Err(StoreError::Corrupt);
        }
        let mut gaps = Vec::with_capacity(rows.len());
        let mut previous = None;
        for row in rows {
            let interval = Interval::new(
                utc_s(row.try_get("start_s")?)?,
                utc_s(row.try_get("end_s")?)?,
            )?;
            let disposition =
                DocumentedGap::for_interval(key, interval).ok_or(StoreError::Corrupt)?;
            let notice =
                GapNotice::from_id(row.try_get("notice_id")?).ok_or(StoreError::Corrupt)?;
            if notice != disposition.notice()
                || row.try_get::<&str, _>("evidence_url")? != notice.evidence_url()
                || row.try_get::<&str, _>("reviewed_on")? != notice.reviewed_on()
                || previous == Some(interval.start())
            {
                return Err(StoreError::Corrupt);
            }
            previous = Some(interval.start());
            gaps.push(StoredDocumentedGap {
                disposition,
                recorded_at: utc_us(row.try_get("recorded_us")?)?,
            });
        }
        Ok(Some(gaps))
    }

    pub async fn close(self) {
        self.readers.close().await;
        if let Some(writer) = self.writer {
            writer.close().await
        }
    }
}
fn decode_observation(
    key: &SeriesKey,
    r: sqlx::sqlite::SqliteRow,
    credit: Option<Credit>,
) -> Result<StoredObservation> {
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
    Ok(StoredObservation {
        local_revision: r.try_get("local_revision")?,
        observation: o,
        credit,
    })
}

// Correct receipt metadata when an identical, externally tagged observation
// was received earlier but its writer transaction executed later. This does
// not create a new content revision; the true earliest known receipt still
// respects the independent publication-time boundary on reads.
async fn preserve_earliest_receipt(
    tx: &mut Tx<'_>,
    local_revision: i64,
    seen_us: i64,
) -> Result<()> {
    sqlx::query("UPDATE observations SET seen_us=? WHERE local_revision=? AND seen_us>?")
        .bind(seen_us)
        .bind(local_revision)
        .bind(seen_us)
        .execute(&mut **tx)
        .await?;
    Ok(())
}

async fn ensure_series(tx: &mut Tx<'_>, s: &SeriesKey) -> Result<()> {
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
    sqlx::query("INSERT INTO series(id,provider,upstream_series,metric,zone,a,b,direction,currency,resolution_seconds,named_link,measurement_end) VALUES(?,?,?,?,?,?,?,?,?,?,?,?) ON CONFLICT(id) DO NOTHING")
        .bind(&id).bind(s.provider.as_str()).bind(s.upstream_series.as_str()).bind(f.metric).bind(f.zone.map(ZoneId::as_str))
        .bind(f.border.map(|b|b.a().as_str())).bind(f.border.map(|b|b.b().as_str())).bind(f.direction).bind(f.currency)
         .bind(i64::from(s.resolution_seconds.get()))
        .bind(f.named_link.map(|link|link.id().as_str())).bind(f.named_link.map(|link|link.measurement_end().as_str()))
        .execute(&mut **tx).await?;
    let exact = exact_series(LATEST_SCHEMA);
    let sql = format!("SELECT 1 FROM series k WHERE {exact}");
    if bind_series(sqlx::query(&sql), s, LATEST_SCHEMA)
        .fetch_optional(&mut **tx)
        .await?
        .is_none()
    {
        return Err(StoreError::Corrupt);
    }
    Ok(())
}

async fn insert_documented_gap(tx: &mut Tx<'_>, key: &SeriesKey, gap: DocumentedGap) -> Result<()> {
    if !gap.covers(key) {
        return Err(StoreError::Coverage);
    }
    ensure_series(tx, key).await?;
    let notice = gap.notice();
    sqlx::query("INSERT INTO documented_gaps(series_id,start_s,end_s,notice_id,evidence_url,reviewed_on,recorded_us)
        VALUES(?,?,?,?,?,?,?) ON CONFLICT(series_id,start_s,end_s,notice_id) DO NOTHING")
        .bind(key.db_id()).bind(gap.interval().start().timestamp()).bind(gap.interval().end().timestamp())
        .bind(notice.id()).bind(notice.evidence_url()).bind(notice.reviewed_on()).bind(Utc::now().timestamp_micros())
        .execute(&mut **tx).await?;
    let existing = sqlx::query(
        "SELECT evidence_url,reviewed_on,recorded_us FROM documented_gaps
        WHERE series_id=? AND start_s=? AND end_s=? AND notice_id=?",
    )
    .bind(key.db_id())
    .bind(gap.interval().start().timestamp())
    .bind(gap.interval().end().timestamp())
    .bind(notice.id())
    .fetch_one(&mut **tx)
    .await?;
    if existing.try_get::<&str, _>("evidence_url")? != notice.evidence_url()
        || existing.try_get::<&str, _>("reviewed_on")? != notice.reviewed_on()
    {
        return Err(StoreError::Corrupt);
    }
    utc_us(existing.try_get("recorded_us")?)?;
    Ok(())
}

async fn insert(tx: &mut Tx<'_>, o: &Observation) -> Result<bool> {
    let s = &o.series;
    ensure_series(tx, s).await?;
    let id = s.db_id();
    let p = &o.provenance;
    let start = o.interval.start().timestamp();
    let end = o.interval.end().timestamp();
    let published = p.published_at.map(|t| t.timestamp_micros());
    let rev = p.source_revision.map(i64::from);
    let seen = p.first_seen.timestamp_micros();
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
        let duplicate: Option<i64> = sqlx::query_scalar(
            "SELECT local_revision FROM observations WHERE series_id=? AND start_s=?
             AND source_revision IS NULL AND published_us IS ? AND value_milli IS ?
             AND quality=? AND adapter_version=? AND rights_version=?
             ORDER BY seen_us ASC,local_revision ASC LIMIT 1",
        )
        .bind(&id)
        .bind(start)
        .bind(published)
        .bind(qty)
        .bind(qual)
        .bind(p.adapter_version.as_str())
        .bind(p.rights_version.as_str())
        .fetch_optional(&mut **tx)
        .await?;
        if let Some(local_revision) = duplicate {
            preserve_earliest_receipt(tx, local_revision, seen).await?;
            return Ok(false);
        }
    }
    let old = if rev.is_some() || published.is_some() {
        // A replay of an older normalization or rights policy must find that
        // exact version even when a newer row is already present. Equal tags
        // under different versions are distinct local revisions.
        sqlx::query(
            "SELECT local_revision,value_milli,quality,published_us,source_revision,adapter_version,rights_version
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
            // Only externally tagged observations can identify an earlier
            // receipt of the same version; untagged A→B→A stays distinct.
            if rev.is_some() || published.is_some() {
                preserve_earliest_receipt(tx, r.try_get("local_revision")?, seen).await?;
            }
            return Ok(false);
        }
        if rev.is_some() && same_rev && same_version {
            return Err(StoreError::Revision);
        }
    }
    sqlx::query("INSERT INTO observations(series_id,start_s,end_s,value_milli,quality,published_us,seen_us,source_revision,adapter_version,rights_version) VALUES(?,?,?,?,?,?,?,?,?,?)")
        .bind(&id).bind(start).bind(end).bind(qty).bind(qual).bind(published).bind(seen).bind(rev)
        .bind(p.adapter_version.as_str()).bind(p.rights_version.as_str()).execute(&mut **tx).await?;
    Ok(true)
}

#[cfg(all(test, unix))]
mod pool_audit_tests {
    use super::*;
    #[tokio::test]
    async fn replaced_file_at_pool_reconnect_is_rejected_before_wal() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("store.sqlite");
        let expected = std::sync::Arc::new(expected_schema(1).await.unwrap());
        let options = SqliteConnectOptions::new()
            .filename(&path)
            .create_if_missing(false);
        // Simulate the real preflight/initialization and pool creation gap
        // without leaving WAL sidecars from an old physical connection.
        let mut valid = SqliteConnection::connect_with(&options.clone().create_if_missing(true))
            .await
            .unwrap();
        sqlx::raw_sql(MIGRATION_V1)
            .execute(&mut valid)
            .await
            .unwrap();
        sqlx::query("PRAGMA user_version=1")
            .execute(&mut valid)
            .await
            .unwrap();
        validate_schema_against(&mut valid, &expected)
            .await
            .unwrap();
        valid.close().await.unwrap();
        let writer = writer_pool_options(expected)
            .acquire_timeout(Duration::from_secs(1))
            .connect_lazy_with(options);
        std::fs::rename(&path, dir.path().join("original.sqlite")).unwrap();
        let mut unrelated = SqliteConnection::connect_with(
            &SqliteConnectOptions::new()
                .filename(&path)
                .create_if_missing(true),
        )
        .await
        .unwrap();
        sqlx::query("CREATE TABLE unrelated(secret TEXT)")
            .execute(&mut unrelated)
            .await
            .unwrap();
        sqlx::query("PRAGMA user_version=1")
            .execute(&mut unrelated)
            .await
            .unwrap();
        unrelated.close().await.unwrap();
        let before = std::fs::read(&path).unwrap();
        assert!(writer.acquire().await.is_err());
        assert_eq!(std::fs::read(&path).unwrap(), before);
        assert!(!dir.path().join("store.sqlite-wal").exists());
        writer.close().await;
    }
}
