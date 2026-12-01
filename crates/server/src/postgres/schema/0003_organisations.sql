-- Organisations, their members and their projects (decision 0006).
--
-- Like accounts, these are not facts about a project: a member can be
-- removed. They are not append-only.

CREATE TABLE organisations (
    id         BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    name       TEXT NOT NULL CHECK (btrim(name) <> ''),
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

-- A member is an email address, trimmed and in lower case. Signing in with
-- an address is what proves it is yours, so an invited person is a member
-- before they have an account.
CREATE TABLE memberships (
    organisation BIGINT NOT NULL REFERENCES organisations (id),
    email        TEXT NOT NULL CHECK (email <> '' AND email = lower(btrim(email))),
    role         TEXT NOT NULL CHECK (role IN ('owner', 'member')),
    added_at     TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (organisation, email)
);

CREATE INDEX memberships_by_email ON memberships (email);

-- A project belongs to one organisation. A project made before this
-- version has none, and nobody reaches it through the API until it is
-- given one.
ALTER TABLE projects
    ADD COLUMN organisation BIGINT REFERENCES organisations (id),
    ADD COLUMN name TEXT CHECK (btrim(name) <> ''),
    ADD CONSTRAINT project_in_organisation_has_a_name
        CHECK (organisation IS NULL OR name IS NOT NULL);

CREATE INDEX projects_by_organisation ON projects (organisation);
