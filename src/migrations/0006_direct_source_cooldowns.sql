-- Operational retry state for the one directly rate-limited supplemental
-- reader. This is not a fetch completion, a measured interval or a provider
-- payload. A reservation records an interrupted/unknown request conservatively.
CREATE TABLE source_cooldowns(
  host TEXT PRIMARY KEY NOT NULL CHECK(host='api.energidataservice.dk'),
  not_before_s INTEGER NOT NULL,
  streak INTEGER NOT NULL CHECK(streak BETWEEN 0 AND 4),
  uncertain INTEGER NOT NULL CHECK(uncertain IN (0,1))
) STRICT, WITHOUT ROWID;
