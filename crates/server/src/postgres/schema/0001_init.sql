-- Tramed's Postgres schema, version 1.
--
-- One database holds every project. Each fact carries its project, and its
-- number is counted inside that project: (project, id) is the key. Every
-- reference between facts includes the project, so a fact can never point
-- at another project's data.
--
-- Facts are append-only (decision 0003): the triggers at the end refuse
-- UPDATE, DELETE and TRUNCATE on every table that holds facts.

CREATE TABLE projects (
    id         BIGSERIAL PRIMARY KEY,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

-- Who acted, by kind and name. Shared by all projects: it holds no project
-- data, only the names facts refer to.
CREATE TABLE actors (
    id   BIGSERIAL PRIMARY KEY,
    kind TEXT NOT NULL CHECK (kind IN ('person', 'agent', 'integration')),
    name TEXT NOT NULL CHECK (length(btrim(name)) > 0),
    UNIQUE (kind, name)
);

CREATE TABLE signals (
    project     BIGINT NOT NULL REFERENCES projects (id),
    id          BIGINT NOT NULL CHECK (id > 0),
    summary     TEXT NOT NULL CHECK (length(btrim(summary)) > 0),
    source      BIGINT NOT NULL REFERENCES actors (id),
    recorded_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (project, id)
);

CREATE TABLE intents (
    project     BIGINT NOT NULL REFERENCES projects (id),
    id          BIGINT NOT NULL CHECK (id > 0),
    kind        TEXT NOT NULL CHECK (kind IN ('feature', 'fix', 'chore')),
    title       TEXT NOT NULL CHECK (length(btrim(title)) > 0),
    reason      TEXT NOT NULL CHECK (length(btrim(reason)) > 0),
    proposed_by BIGINT NOT NULL REFERENCES actors (id),
    recorded_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (project, id)
);

CREATE TABLE criteria (
    project     BIGINT NOT NULL,
    id          BIGINT NOT NULL CHECK (id > 0),
    intent      BIGINT NOT NULL,
    statement   TEXT NOT NULL CHECK (length(btrim(statement)) > 0),
    proposed_by BIGINT NOT NULL REFERENCES actors (id),
    recorded_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (project, id),
    -- Lets an approval name a criterion together with its intent.
    UNIQUE (project, intent, id),
    FOREIGN KEY (project, intent) REFERENCES intents (project, id)
);

-- An approval records the last criterion that existed when it was given. A
-- criterion added later is not covered: the intent waits again.
CREATE TABLE intent_approvals (
    seq            BIGSERIAL PRIMARY KEY,
    project        BIGINT NOT NULL,
    intent         BIGINT NOT NULL,
    last_criterion BIGINT NOT NULL,
    approved_by    BIGINT NOT NULL REFERENCES actors (id),
    recorded_at    TIMESTAMPTZ NOT NULL DEFAULT now(),
    -- An approval covers a criterion of its own intent.
    FOREIGN KEY (project, intent, last_criterion) REFERENCES criteria (project, intent, id)
);
CREATE INDEX intent_approvals_by_intent ON intent_approvals (project, intent);

CREATE TABLE decisions (
    project     BIGINT NOT NULL REFERENCES projects (id),
    id          BIGINT NOT NULL CHECK (id > 0),
    title       TEXT NOT NULL CHECK (length(btrim(title)) > 0),
    choice      TEXT NOT NULL CHECK (length(btrim(choice)) > 0),
    reason      TEXT NOT NULL CHECK (length(btrim(reason)) > 0),
    author      BIGINT NOT NULL REFERENCES actors (id),
    recorded_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (project, id)
);

CREATE TABLE plans (
    project     BIGINT NOT NULL,
    id          BIGINT NOT NULL CHECK (id > 0),
    intent      BIGINT NOT NULL,
    author      BIGINT NOT NULL REFERENCES actors (id),
    recorded_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (project, id),
    FOREIGN KEY (project, intent) REFERENCES intents (project, id)
);
CREATE INDEX plans_by_intent ON plans (project, intent);

CREATE TABLE steps (
    project  BIGINT NOT NULL,
    id       BIGINT NOT NULL CHECK (id > 0),
    plan     BIGINT NOT NULL,
    position INTEGER NOT NULL CHECK (position >= 0),
    title    TEXT NOT NULL CHECK (length(btrim(title)) > 0),
    PRIMARY KEY (project, id),
    UNIQUE (project, plan, position),
    -- Lets a dependency name a step together with its plan.
    UNIQUE (project, plan, id),
    FOREIGN KEY (project, plan) REFERENCES plans (project, id)
);

CREATE TABLE step_dependencies (
    project    BIGINT NOT NULL,
    plan       BIGINT NOT NULL,
    step       BIGINT NOT NULL,
    depends_on BIGINT NOT NULL,
    PRIMARY KEY (project, step, depends_on),
    CHECK (step <> depends_on),
    -- Both ends are steps of the same plan.
    FOREIGN KEY (project, plan, step) REFERENCES steps (project, plan, id),
    FOREIGN KEY (project, plan, depends_on) REFERENCES steps (project, plan, id)
);

CREATE TABLE runs (
    project     BIGINT NOT NULL REFERENCES projects (id),
    id          BIGINT NOT NULL CHECK (id > 0),
    author      BIGINT NOT NULL REFERENCES actors (id),
    branch      TEXT CHECK (branch IS NULL OR length(btrim(branch)) > 0),
    session     TEXT CHECK (session IS NULL OR length(btrim(session)) > 0),
    recorded_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (project, id)
);
CREATE INDEX runs_by_session ON runs (project, session);

-- What a run works on. The latest row for a run is the one that counts.
CREATE TABLE run_assignments (
    seq         BIGSERIAL PRIMARY KEY,
    project     BIGINT NOT NULL,
    run         BIGINT NOT NULL,
    intent      BIGINT NOT NULL,
    step        BIGINT,
    recorded_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    FOREIGN KEY (project, run) REFERENCES runs (project, id),
    FOREIGN KEY (project, intent) REFERENCES intents (project, id),
    FOREIGN KEY (project, step) REFERENCES steps (project, id)
);
CREATE INDEX run_assignments_by_run ON run_assignments (project, run);

CREATE TABLE run_events (
    seq         BIGSERIAL PRIMARY KEY,
    project     BIGINT NOT NULL,
    run         BIGINT NOT NULL,
    kind        TEXT NOT NULL CHECK (kind IN ('ended', 'resumed')),
    reason      TEXT CHECK (reason IS NULL OR length(btrim(reason)) > 0),
    recorded_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    CHECK ((kind = 'ended') = (reason IS NOT NULL)),
    FOREIGN KEY (project, run) REFERENCES runs (project, id)
);
CREATE INDEX run_events_by_run ON run_events (project, run);

-- A proof stores the level its author claimed, never a granted level: that
-- one is worked out again from the evidence each time the proof is read.
CREATE TABLE proofs (
    project       BIGINT NOT NULL,
    id            BIGINT NOT NULL CHECK (id > 0),
    criterion     BIGINT NOT NULL,
    commit_sha    TEXT NOT NULL CHECK (commit_sha ~ '^([0-9a-f]{40}|[0-9a-f]{64})$'),
    verdict       TEXT NOT NULL CHECK (verdict IN ('established', 'owed', 'invalid', 'broken')),
    claimed_level TEXT NOT NULL CHECK (claimed_level IN ('T0', 'T1', 'T2', 'T3', 'T4')),
    author        BIGINT NOT NULL REFERENCES actors (id),
    recorded_at   TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (project, id),
    FOREIGN KEY (project, criterion) REFERENCES criteria (project, id)
);
CREATE INDEX proofs_by_criterion ON proofs (project, criterion);
CREATE INDEX proofs_by_commit ON proofs (project, commit_sha);

CREATE TABLE proof_evidence (
    seq         BIGSERIAL PRIMARY KEY,
    project     BIGINT NOT NULL,
    proof       BIGINT NOT NULL,
    kind        TEXT NOT NULL CHECK (kind IN
                    ('claim', 'code_citation', 'test', 'reproduction', 'fix_confirmed')),
    detail      TEXT NOT NULL CHECK (length(btrim(detail)) > 0),
    location    TEXT CHECK (location IS NULL OR length(btrim(location)) > 0),
    added_by    BIGINT NOT NULL REFERENCES actors (id),
    recorded_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    CHECK ((kind = 'code_citation') = (location IS NOT NULL)),
    FOREIGN KEY (project, proof) REFERENCES proofs (project, id)
);
CREATE INDEX proof_evidence_by_proof ON proof_evidence (project, proof);

CREATE TABLE proof_paths (
    project BIGINT NOT NULL,
    proof   BIGINT NOT NULL,
    path    TEXT NOT NULL CHECK (length(path) > 0
                                 AND path NOT LIKE '/%'
                                 AND path NOT LIKE '%/'),
    PRIMARY KEY (project, proof, path),
    FOREIGN KEY (project, proof) REFERENCES proofs (project, id)
);

-- Rules the schema keeps even for someone writing to the database directly.

CREATE FUNCTION approval_by_a_person() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    IF (SELECT kind FROM actors WHERE id = NEW.approved_by) IS DISTINCT FROM 'person' THEN
        RAISE EXCEPTION 'only a person can approve an intent';
    END IF;
    RETURN NEW;
END $$;
CREATE TRIGGER intent_approvals_person_only BEFORE INSERT ON intent_approvals
FOR EACH ROW EXECUTE FUNCTION approval_by_a_person();

CREATE FUNCTION assignment_step_of_intent() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    IF NEW.step IS NOT NULL AND (
        SELECT p.intent FROM steps s
        JOIN plans p ON p.project = s.project AND p.id = s.plan
        WHERE s.project = NEW.project AND s.id = NEW.step
    ) IS DISTINCT FROM NEW.intent THEN
        RAISE EXCEPTION 'a run can only work on a step of a plan of its intent';
    END IF;
    RETURN NEW;
END $$;
CREATE TRIGGER run_assignments_step_of_intent BEFORE INSERT ON run_assignments
FOR EACH ROW EXECUTE FUNCTION assignment_step_of_intent();

CREATE FUNCTION evidence_author_rule() RETURNS trigger LANGUAGE plpgsql AS $$
DECLARE
    author BIGINT;
    has_evidence BOOLEAN;
BEGIN
    SELECT p.author INTO author FROM proofs p
    WHERE p.project = NEW.project AND p.id = NEW.proof;
    SELECT EXISTS (
        SELECT 1 FROM proof_evidence e WHERE e.project = NEW.project AND e.proof = NEW.proof
    ) INTO has_evidence;
    IF NOT has_evidence AND NEW.added_by IS DISTINCT FROM author THEN
        RAISE EXCEPTION 'the first evidence of a proof comes from its author';
    END IF;
    IF has_evidence AND NEW.added_by IS NOT DISTINCT FROM author THEN
        RAISE EXCEPTION 'the author of a proof cannot raise its level';
    END IF;
    RETURN NEW;
END $$;
CREATE TRIGGER proof_evidence_author_rule BEFORE INSERT ON proof_evidence
FOR EACH ROW EXECUTE FUNCTION evidence_author_rule();

-- Append-only.

CREATE FUNCTION facts_are_append_only() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    RAISE EXCEPTION 'facts are append-only';
END $$;

DO $$
DECLARE
    fact_table TEXT;
BEGIN
    FOREACH fact_table IN ARRAY ARRAY[
        'projects', 'actors', 'signals', 'intents', 'criteria', 'intent_approvals',
        'decisions', 'plans', 'steps', 'step_dependencies', 'runs', 'run_assignments',
        'run_events', 'proofs', 'proof_evidence', 'proof_paths'
    ] LOOP
        EXECUTE format(
            'CREATE TRIGGER %I BEFORE UPDATE OR DELETE ON %I
             FOR EACH ROW EXECUTE FUNCTION facts_are_append_only()',
            fact_table || '_no_change', fact_table);
        EXECUTE format(
            'CREATE TRIGGER %I BEFORE TRUNCATE ON %I
             FOR EACH STATEMENT EXECUTE FUNCTION facts_are_append_only()',
            fact_table || '_no_truncate', fact_table);
    END LOOP;
END $$;
