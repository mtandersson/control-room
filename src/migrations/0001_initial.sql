-- One database for everything the server has read. Times are Unix seconds, UTC.

-- What is measured, where, and by whom. Two sources of the same thing are two
-- series: neither overwrites the other, and the reader chooses.
CREATE TABLE series(
  id        INTEGER PRIMARY KEY,
  measure   TEXT NOT NULL CHECK(measure<>''),
  area_kind TEXT NOT NULL CHECK(area_kind IN ('zone','country','border','currency')),
  area      TEXT NOT NULL CHECK(area<>''),
  -- Borders only. Positive values go from area to to_area.
  to_area   TEXT NOT NULL DEFAULT '',
  -- Type of production, or which measure of capacity.
  variant   TEXT NOT NULL DEFAULT '',
  source    TEXT NOT NULL CHECK(source<>''),
  unit      TEXT NOT NULL CHECK(unit<>''),
  CHECK((area_kind='border')=(to_area<>'')),
  UNIQUE(measure,area_kind,area,to_area,variant,source,unit)
) STRICT;

-- One value for one half-open interval. A missing value has no row; zero is
-- zero. A revised value replaces the earlier one.
CREATE TABLE observations(
  series_id INTEGER NOT NULL REFERENCES series(id),
  start_s   INTEGER NOT NULL,
  end_s     INTEGER NOT NULL,
  value     REAL NOT NULL CHECK(abs(value)<1e12),
  estimated INTEGER NOT NULL DEFAULT 0 CHECK(estimated IN (0,1)),
  -- When this value was stored, to find what a faulty read has changed.
  written_s INTEGER NOT NULL,
  PRIMARY KEY(series_id,start_s),
  -- At most a month, with a clock change.
  CHECK(end_s>start_s AND end_s-start_s<=2764800)
) STRICT, WITHOUT ROWID;

CREATE TRIGGER observations_do_not_overlap BEFORE INSERT ON observations
WHEN EXISTS(
  SELECT 1 FROM observations
  WHERE series_id=NEW.series_id
    AND start_s=(SELECT max(start_s) FROM observations
                 WHERE series_id=NEW.series_id AND start_s<NEW.end_s)
    AND end_s>NEW.start_s
    -- The same start is the primary key's to refuse.
    AND start_s<>NEW.start_s)
BEGIN SELECT RAISE(ABORT,'overlapping interval'); END;

-- One row per source and request. An empty answer is also an answer.
CREATE TABLE fetches(
  job            TEXT PRIMARY KEY NOT NULL,
  attempted_s    INTEGER NOT NULL,
  succeeded_s    INTEGER,
  -- The latest attempt failed, wholly or in part.
  failed         INTEGER NOT NULL CHECK(failed IN (0,1)),
  -- One contiguous range that has been read.
  covered_from_s INTEGER,
  covered_to_s   INTEGER,
  CHECK((covered_from_s IS NULL)=(covered_to_s IS NULL)),
  CHECK(covered_from_s IS NULL OR covered_to_s>=covered_from_s)
) STRICT, WITHOUT ROWID;
