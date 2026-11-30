-- Schema version 2: plans with steps, runs, proofs with their evidence.
-- Same contract as version 1: facts are added, never changed or removed.

CREATE TABLE plans (
    id          INTEGER PRIMARY KEY,
    intent      INTEGER NOT NULL REFERENCES intents (id),
    author      INTEGER NOT NULL REFERENCES actors (id),
    recorded_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
) STRICT;

CREATE INDEX plans_by_intent ON plans (intent);

CREATE TABLE steps (
    id       INTEGER PRIMARY KEY,
    plan     INTEGER NOT NULL REFERENCES plans (id),
    position INTEGER NOT NULL CHECK (position >= 0),
    title    TEXT NOT NULL CHECK (length(trim(title)) > 0),
    UNIQUE (plan, position)
) STRICT;

CREATE TABLE step_dependencies (
    step       INTEGER NOT NULL REFERENCES steps (id),
    depends_on INTEGER NOT NULL REFERENCES steps (id),
    PRIMARY KEY (step, depends_on),
    CHECK (step <> depends_on)
) STRICT, WITHOUT ROWID;

CREATE TRIGGER step_dependencies_same_plan
BEFORE INSERT ON step_dependencies
WHEN (SELECT plan FROM steps WHERE id = NEW.step)
     IS NOT (SELECT plan FROM steps WHERE id = NEW.depends_on)
BEGIN
    SELECT RAISE (ABORT, 'a step can only depend on a step of the same plan');
END;

-- A run starts knowing who runs it and, when available, the branch and the
-- agent session. What it works on is a separate fact, because a run recorded
-- by a hook learns it later.
CREATE TABLE runs (
    id          INTEGER PRIMARY KEY,
    author      INTEGER NOT NULL REFERENCES actors (id),
    branch      TEXT CHECK (branch IS NULL OR length(trim(branch)) > 0),
    session     TEXT CHECK (session IS NULL OR length(trim(session)) > 0),
    recorded_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
) STRICT;

-- The latest assignment of a run is the one that counts.
CREATE TABLE run_assignments (
    id          INTEGER PRIMARY KEY,
    run         INTEGER NOT NULL REFERENCES runs (id),
    intent      INTEGER NOT NULL REFERENCES intents (id),
    step        INTEGER REFERENCES steps (id),
    recorded_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
) STRICT;

CREATE INDEX run_assignments_by_run ON run_assignments (run);

CREATE TRIGGER run_assignments_step_of_intent
BEFORE INSERT ON run_assignments
WHEN NEW.step IS NOT NULL
     AND (SELECT p.intent FROM steps s JOIN plans p ON p.id = s.plan WHERE s.id = NEW.step)
         IS NOT NEW.intent
BEGIN
    SELECT RAISE (ABORT, 'a run can only work on a step of a plan of its intent');
END;

-- The level a proof reaches is not stored. It is computed from the claimed
-- level and the evidence, by the same code that accepted the proof.
CREATE TABLE proofs (
    id            INTEGER PRIMARY KEY,
    criterion     INTEGER NOT NULL REFERENCES criteria (id),
    commit_sha    TEXT NOT NULL CHECK (length(commit_sha) IN (40, 64)
                                       AND commit_sha NOT GLOB '*[^0-9a-f]*'),
    verdict       TEXT NOT NULL CHECK (verdict IN ('established', 'owed', 'invalid', 'broken')),
    claimed_level TEXT NOT NULL CHECK (claimed_level IN ('T0', 'T1', 'T2', 'T3', 'T4')),
    author        INTEGER NOT NULL REFERENCES actors (id),
    recorded_at   TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
) STRICT;

CREATE INDEX proofs_by_criterion ON proofs (criterion);
CREATE INDEX proofs_by_commit ON proofs (commit_sha);

-- The first evidence of a proof is its author's. Each later one is a raise
-- by someone else.
CREATE TABLE proof_evidence (
    id          INTEGER PRIMARY KEY,
    proof       INTEGER NOT NULL REFERENCES proofs (id),
    kind        TEXT NOT NULL CHECK (kind IN
                    ('claim', 'code_citation', 'test', 'reproduction', 'fix_confirmed')),
    detail      TEXT NOT NULL CHECK (length(trim(detail)) > 0),
    location    TEXT CHECK (location IS NULL OR length(trim(location)) > 0),
    added_by    INTEGER NOT NULL REFERENCES actors (id),
    recorded_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
    CHECK ((kind = 'code_citation') = (location IS NOT NULL))
) STRICT;

CREATE INDEX proof_evidence_by_proof ON proof_evidence (proof);

CREATE TRIGGER proof_evidence_first_is_the_authors
BEFORE INSERT ON proof_evidence
WHEN NOT EXISTS (SELECT 1 FROM proof_evidence WHERE proof = NEW.proof)
     AND NEW.added_by IS NOT (SELECT author FROM proofs WHERE id = NEW.proof)
BEGIN
    SELECT RAISE (ABORT, 'the first evidence of a proof comes from its author');
END;

CREATE TRIGGER proof_evidence_no_self_raise
BEFORE INSERT ON proof_evidence
WHEN EXISTS (SELECT 1 FROM proof_evidence WHERE proof = NEW.proof)
     AND NEW.added_by IS (SELECT author FROM proofs WHERE id = NEW.proof)
BEGIN
    SELECT RAISE (ABORT, 'the author of a proof cannot raise its level');
END;

CREATE TRIGGER plans_no_update BEFORE UPDATE ON plans
BEGIN SELECT RAISE (ABORT, 'facts are append-only'); END;
CREATE TRIGGER plans_no_delete BEFORE DELETE ON plans
BEGIN SELECT RAISE (ABORT, 'facts are append-only'); END;
CREATE TRIGGER steps_no_update BEFORE UPDATE ON steps
BEGIN SELECT RAISE (ABORT, 'facts are append-only'); END;
CREATE TRIGGER steps_no_delete BEFORE DELETE ON steps
BEGIN SELECT RAISE (ABORT, 'facts are append-only'); END;
CREATE TRIGGER step_dependencies_no_update BEFORE UPDATE ON step_dependencies
BEGIN SELECT RAISE (ABORT, 'facts are append-only'); END;
CREATE TRIGGER step_dependencies_no_delete BEFORE DELETE ON step_dependencies
BEGIN SELECT RAISE (ABORT, 'facts are append-only'); END;
CREATE TRIGGER runs_no_update BEFORE UPDATE ON runs
BEGIN SELECT RAISE (ABORT, 'facts are append-only'); END;
CREATE TRIGGER runs_no_delete BEFORE DELETE ON runs
BEGIN SELECT RAISE (ABORT, 'facts are append-only'); END;
CREATE TRIGGER run_assignments_no_update BEFORE UPDATE ON run_assignments
BEGIN SELECT RAISE (ABORT, 'facts are append-only'); END;
CREATE TRIGGER run_assignments_no_delete BEFORE DELETE ON run_assignments
BEGIN SELECT RAISE (ABORT, 'facts are append-only'); END;
CREATE TRIGGER proofs_no_update BEFORE UPDATE ON proofs
BEGIN SELECT RAISE (ABORT, 'facts are append-only'); END;
CREATE TRIGGER proofs_no_delete BEFORE DELETE ON proofs
BEGIN SELECT RAISE (ABORT, 'facts are append-only'); END;
CREATE TRIGGER proof_evidence_no_update BEFORE UPDATE ON proof_evidence
BEGIN SELECT RAISE (ABORT, 'facts are append-only'); END;
CREATE TRIGGER proof_evidence_no_delete BEFORE DELETE ON proof_evidence
BEGIN SELECT RAISE (ABORT, 'facts are append-only'); END;
