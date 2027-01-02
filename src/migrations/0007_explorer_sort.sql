-- Per-series ordered seeks for the owner-only all-date explorer. The primary
-- key already covers time and metadata sorts; these cover actual raw values,
-- write times and the three stored quality labels (in their display order).
CREATE INDEX observations_explorer_value ON observations(series_id,value,start_s);
CREATE INDEX observations_explorer_written ON observations(series_id,written_s,start_s);
CREATE INDEX observations_explorer_status ON observations(series_id,
  CASE WHEN grid_interval_unverified=1 THEN 3 WHEN estimated=0 THEN 2 ELSE 0 END,start_s);
