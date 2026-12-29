-- The base physical observation shape is shared, but explicit named-link
-- identity is coupled to its measurement end on the same series row.
-- Existing rows gain two NULLs and retain their original canonical IDs.
ALTER TABLE series ADD COLUMN named_link TEXT;
ALTER TABLE series ADD COLUMN measurement_end TEXT REFERENCES zones
  CHECK (
    (named_link IS NULL AND measurement_end IS NULL) OR
    (named_link IS NOT NULL AND length(named_link)>0 AND measurement_end IS NOT NULL
      AND metric='actual_physical_flow' AND a IS NOT NULL AND b IS NOT NULL
      AND (measurement_end=a OR measurement_end=b))
  );
