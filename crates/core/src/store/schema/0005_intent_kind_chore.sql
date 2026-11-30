-- Schema version 5: an intent can be a chore (upkeep with no change in
-- behaviour), next to a feature and a fix.
--
-- SQLite cannot change a CHECK constraint in place, so the table is rebuilt:
-- same columns, same rows, same identifiers. The tables that refer to
-- `intents` by name keep pointing at it. Migrations run with foreign keys
-- off and are checked as a whole before they are committed.

CREATE TABLE intents_rebuilt (
    id          INTEGER PRIMARY KEY,
    kind        TEXT NOT NULL CHECK (kind IN ('feature', 'fix', 'chore')),
    title       TEXT NOT NULL CHECK (length(trim(title)) > 0),
    reason      TEXT NOT NULL CHECK (length(trim(reason)) > 0),
    proposed_by INTEGER NOT NULL REFERENCES actors (id),
    recorded_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
) STRICT;

INSERT INTO intents_rebuilt (id, kind, title, reason, proposed_by, recorded_at)
SELECT id, kind, title, reason, proposed_by, recorded_at FROM intents;

DROP TABLE intents;
ALTER TABLE intents_rebuilt RENAME TO intents;

CREATE TRIGGER intents_no_update BEFORE UPDATE ON intents
BEGIN SELECT RAISE (ABORT, 'facts are append-only'); END;
CREATE TRIGGER intents_no_delete BEFORE DELETE ON intents
BEGIN SELECT RAISE (ABORT, 'facts are append-only'); END;
