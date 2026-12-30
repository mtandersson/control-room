-- Which versions of the tables this file has had. The server decides what to
-- run by PRAGMA user_version, set in the same transaction as these rows.
CREATE TABLE schema_migrations(
  version     INTEGER PRIMARY KEY CHECK(version>0),
  -- Unknown for what was applied before this table existed.
  applied_s   INTEGER,
  app_version TEXT CHECK(app_version<>''),
  CHECK((applied_s IS NULL)=(app_version IS NULL))
) STRICT;
INSERT INTO schema_migrations(version) VALUES(1);
