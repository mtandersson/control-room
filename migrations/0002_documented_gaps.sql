CREATE TABLE documented_gaps(
  series_id TEXT NOT NULL REFERENCES series,
  start_s INTEGER NOT NULL,
  end_s INTEGER NOT NULL CHECK(end_s > start_s),
  notice_id TEXT NOT NULL,
  evidence_url TEXT NOT NULL,
  reviewed_on TEXT NOT NULL,
  recorded_us INTEGER NOT NULL,
  PRIMARY KEY(series_id,start_s,end_s,notice_id)
) STRICT;
CREATE INDEX documented_gaps_interval ON documented_gaps(series_id,start_s,end_s,recorded_us);
