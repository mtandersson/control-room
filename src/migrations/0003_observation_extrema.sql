-- Peak comparisons seek the first few nonzero reported readings in either
-- direction of a single series, optionally restricted to an earlier instant.
CREATE INDEX observations_reported_extrema
ON observations(series_id,value,start_s,end_s)
WHERE estimated=0 AND value<>0;
