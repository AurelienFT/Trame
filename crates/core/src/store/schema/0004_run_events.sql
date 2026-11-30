-- Schema version 4: when a run ends and when it is picked up again. The
-- latest event of a run says whether it is still going.

CREATE TABLE run_events (
    id          INTEGER PRIMARY KEY,
    run         INTEGER NOT NULL REFERENCES runs (id),
    kind        TEXT NOT NULL CHECK (kind IN ('ended', 'resumed')),
    reason      TEXT CHECK (reason IS NULL OR length(trim(reason)) > 0),
    recorded_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
    CHECK ((kind = 'ended') = (reason IS NOT NULL))
) STRICT;

CREATE INDEX run_events_by_run ON run_events (run);
CREATE INDEX runs_by_session ON runs (session);

CREATE TRIGGER run_events_no_update BEFORE UPDATE ON run_events
BEGIN SELECT RAISE (ABORT, 'facts are append-only'); END;
CREATE TRIGGER run_events_no_delete BEFORE DELETE ON run_events
BEGIN SELECT RAISE (ABORT, 'facts are append-only'); END;
