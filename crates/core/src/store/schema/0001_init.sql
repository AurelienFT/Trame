-- Schema version 1: actors, signals, intents with criteria and approvals,
-- decisions. Every table holds facts: rows are added, never changed or
-- removed. Current state is computed from them.

CREATE TABLE actors (
    id   INTEGER PRIMARY KEY,
    kind TEXT NOT NULL CHECK (kind IN ('person', 'agent', 'integration')),
    name TEXT NOT NULL CHECK (length(trim(name)) > 0),
    UNIQUE (kind, name)
) STRICT;

CREATE TABLE signals (
    id          INTEGER PRIMARY KEY,
    summary     TEXT NOT NULL CHECK (length(trim(summary)) > 0),
    source      INTEGER NOT NULL REFERENCES actors (id),
    recorded_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
) STRICT;

CREATE TABLE intents (
    id          INTEGER PRIMARY KEY,
    kind        TEXT NOT NULL CHECK (kind IN ('feature', 'fix')),
    title       TEXT NOT NULL CHECK (length(trim(title)) > 0),
    reason      TEXT NOT NULL CHECK (length(trim(reason)) > 0),
    proposed_by INTEGER NOT NULL REFERENCES actors (id),
    recorded_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
) STRICT;

CREATE TABLE criteria (
    id          INTEGER PRIMARY KEY,
    intent      INTEGER NOT NULL REFERENCES intents (id),
    statement   TEXT NOT NULL CHECK (length(trim(statement)) > 0),
    proposed_by INTEGER NOT NULL REFERENCES actors (id),
    recorded_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
) STRICT;

CREATE INDEX criteria_by_intent ON criteria (intent);

-- An approval covers the intent's criteria up to `last_criterion`. A
-- criterion added later is not covered, so the intent is pending again.
CREATE TABLE intent_approvals (
    id             INTEGER PRIMARY KEY,
    intent         INTEGER NOT NULL REFERENCES intents (id),
    last_criterion INTEGER NOT NULL REFERENCES criteria (id),
    approved_by    INTEGER NOT NULL REFERENCES actors (id),
    recorded_at    TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
) STRICT;

CREATE INDEX intent_approvals_by_intent ON intent_approvals (intent);

CREATE TRIGGER intent_approvals_person_only
BEFORE INSERT ON intent_approvals
WHEN (SELECT kind FROM actors WHERE id = NEW.approved_by) IS NOT 'person'
BEGIN
    SELECT RAISE (ABORT, 'only a person can approve an intent');
END;

CREATE TRIGGER intent_approvals_own_criterion
BEFORE INSERT ON intent_approvals
WHEN (SELECT intent FROM criteria WHERE id = NEW.last_criterion) IS NOT NEW.intent
BEGIN
    SELECT RAISE (ABORT, 'an approval must cover a criterion of its own intent');
END;

CREATE TABLE decisions (
    id          INTEGER PRIMARY KEY,
    title       TEXT NOT NULL CHECK (length(trim(title)) > 0),
    choice      TEXT NOT NULL CHECK (length(trim(choice)) > 0),
    reason      TEXT NOT NULL CHECK (length(trim(reason)) > 0),
    author      INTEGER NOT NULL REFERENCES actors (id),
    recorded_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
) STRICT;

-- Facts are append-only.
CREATE TRIGGER actors_no_update BEFORE UPDATE ON actors
BEGIN SELECT RAISE (ABORT, 'facts are append-only'); END;
CREATE TRIGGER actors_no_delete BEFORE DELETE ON actors
BEGIN SELECT RAISE (ABORT, 'facts are append-only'); END;
CREATE TRIGGER signals_no_update BEFORE UPDATE ON signals
BEGIN SELECT RAISE (ABORT, 'facts are append-only'); END;
CREATE TRIGGER signals_no_delete BEFORE DELETE ON signals
BEGIN SELECT RAISE (ABORT, 'facts are append-only'); END;
CREATE TRIGGER intents_no_update BEFORE UPDATE ON intents
BEGIN SELECT RAISE (ABORT, 'facts are append-only'); END;
CREATE TRIGGER intents_no_delete BEFORE DELETE ON intents
BEGIN SELECT RAISE (ABORT, 'facts are append-only'); END;
CREATE TRIGGER criteria_no_update BEFORE UPDATE ON criteria
BEGIN SELECT RAISE (ABORT, 'facts are append-only'); END;
CREATE TRIGGER criteria_no_delete BEFORE DELETE ON criteria
BEGIN SELECT RAISE (ABORT, 'facts are append-only'); END;
CREATE TRIGGER intent_approvals_no_update BEFORE UPDATE ON intent_approvals
BEGIN SELECT RAISE (ABORT, 'facts are append-only'); END;
CREATE TRIGGER intent_approvals_no_delete BEFORE DELETE ON intent_approvals
BEGIN SELECT RAISE (ABORT, 'facts are append-only'); END;
CREATE TRIGGER decisions_no_update BEFORE UPDATE ON decisions
BEGIN SELECT RAISE (ABORT, 'facts are append-only'); END;
CREATE TRIGGER decisions_no_delete BEFORE DELETE ON decisions
BEGIN SELECT RAISE (ABORT, 'facts are append-only'); END;
