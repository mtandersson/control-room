-- Before native-slot validation, Grid imports sometimes inferred the duration
-- from spacing. There is no historical resolution label or parser version.
-- Conservatively mark the entire previously stored Grid population; do not
-- change a value, interval, estimate flag or original write time.
ALTER TABLE observations ADD COLUMN grid_interval_unverified INTEGER NOT NULL DEFAULT 0 CHECK(grid_interval_unverified IN (0,1));
UPDATE observations SET grid_interval_unverified=1
 WHERE series_id IN (SELECT id FROM series WHERE source GLOB 'rebase-*');

-- Keep the existing ordered, covering peak lookup over qualified rows only.
DROP INDEX observations_reported_extrema;
CREATE INDEX observations_reported_extrema ON observations(series_id,value,start_s,end_s)
 WHERE estimated=0 AND value<>0 AND grid_interval_unverified=0;
