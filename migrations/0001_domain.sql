CREATE TABLE zones(id TEXT PRIMARY KEY NOT NULL) STRICT;
CREATE TABLE sources(id TEXT PRIMARY KEY NOT NULL, origin TEXT NOT NULL CHECK(origin IN ('provider','synthetic'))) STRICT;
CREATE TABLE borders(a TEXT NOT NULL REFERENCES zones, b TEXT NOT NULL REFERENCES zones, CHECK(a<b), PRIMARY KEY(a,b)) STRICT;
CREATE TABLE zone_mappings(
  provider TEXT NOT NULL REFERENCES sources, alias TEXT NOT NULL, zone TEXT NOT NULL REFERENCES zones,
  valid_from INTEGER NOT NULL, valid_until INTEGER NOT NULL CHECK(valid_until>valid_from),
  PRIMARY KEY(provider,alias,valid_from)
) STRICT;
CREATE TRIGGER non_overlapping_zone_mappings BEFORE INSERT ON zone_mappings
WHEN EXISTS(SELECT 1 FROM zone_mappings m WHERE m.provider=NEW.provider AND m.alias=NEW.alias
  AND m.valid_from<NEW.valid_until AND NEW.valid_from<m.valid_until)
BEGIN SELECT RAISE(ABORT,'overlapping provider zone mapping'); END;

CREATE TABLE series(
  id TEXT PRIMARY KEY NOT NULL, provider TEXT NOT NULL REFERENCES sources, upstream_series TEXT NOT NULL,
  metric TEXT NOT NULL, zone TEXT REFERENCES zones, a TEXT, b TEXT, direction TEXT, currency TEXT,
  resolution_seconds INTEGER NOT NULL CHECK(resolution_seconds>0),
  FOREIGN KEY(a,b) REFERENCES borders,
  CHECK(
    (metric IN ('actual_physical_flow','scheduled_exchange') AND a IS NOT NULL AND b IS NOT NULL AND zone IS NULL AND direction IS NULL AND currency IS NULL) OR
    (metric='transfer_capacity' AND a IS NOT NULL AND b IS NOT NULL AND zone IS NULL AND direction IS NOT NULL AND direction IN ('a_to_b','b_to_a') AND currency IS NULL) OR
    (metric='day_ahead_price' AND zone IS NOT NULL AND a IS NULL AND b IS NULL AND direction IS NULL AND currency IS NOT NULL AND length(currency)=3 AND currency NOT GLOB '*[^A-Z]*') OR
    (metric='delivered_energy' AND zone IS NOT NULL AND a IS NULL AND b IS NULL AND direction IS NULL AND currency IS NULL)
  )
) STRICT;
CREATE TABLE observations(
  local_revision INTEGER PRIMARY KEY, series_id TEXT NOT NULL REFERENCES series,
  start_s INTEGER NOT NULL, end_s INTEGER NOT NULL CHECK(end_s>start_s), value_milli INTEGER,
  quality TEXT NOT NULL CHECK(quality IN ('reported','preliminary','estimated','corrected','missing')),
  published_us INTEGER, seen_us INTEGER NOT NULL, source_revision INTEGER CHECK(source_revision>=0),
  adapter_version TEXT NOT NULL, rights_version TEXT NOT NULL,
  CHECK((quality='missing')=(value_milli IS NULL))
) STRICT;
CREATE INDEX observations_interval ON observations(series_id,start_s,end_s,source_revision DESC,published_us DESC,seen_us DESC,local_revision DESC);
CREATE TABLE ingest_state(
  provider TEXT NOT NULL REFERENCES sources, stream TEXT NOT NULL, through_s INTEGER NOT NULL,
  PRIMARY KEY(provider,stream)
) STRICT;
