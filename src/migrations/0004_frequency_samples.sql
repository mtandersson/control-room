-- Instantaneous frequency is not a power/energy delivery interval. Retain one
-- actual measurement per UTC minute and synchronous area/publisher.
CREATE TABLE frequency_samples (
    area TEXT NOT NULL CHECK(area IN ('NSA','CESA','GBSA','ISA')),
    source TEXT NOT NULL CHECK(source<>''),
    minute_s INTEGER NOT NULL,
    measured_ns INTEGER NOT NULL,
    hz REAL NOT NULL CHECK(hz>0 AND hz<1000),
    CHECK(measured_ns>=minute_s*1000000000 AND measured_ns<(minute_s+60)*1000000000),
    PRIMARY KEY(area,source,minute_s)
) STRICT, WITHOUT ROWID;
