-- Accounts and credentials (decision 0006).
--
-- These are not facts about a project: a session ends, a token is revoked,
-- a code is used up. So these tables are not append-only, unlike the ones
-- of 0001.
--
-- No secret is stored, only its SHA-256 digest.

CREATE TABLE users (
    id         BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    -- Trimmed and in lower case: one account per address.
    email      TEXT NOT NULL UNIQUE CHECK (email <> '' AND email = lower(btrim(email))),
    -- The name the person's work is recorded under.
    name       TEXT NOT NULL CHECK (btrim(name) <> ''),
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

-- A code sent by email. The row is removed when the code is used.
CREATE TABLE sign_in_codes (
    digest     BYTEA PRIMARY KEY CHECK (octet_length(digest) = 32),
    email      TEXT NOT NULL,
    expires_at TIMESTAMPTZ NOT NULL
);

-- A session (a person signed in themselves) or a token (a tool acting for
-- a person).
CREATE TABLE credentials (
    digest     BYTEA PRIMARY KEY CHECK (octet_length(digest) = 32),
    user_id    BIGINT NOT NULL REFERENCES users (id),
    kind       TEXT NOT NULL CHECK (kind IN ('session', 'token')),
    -- What a token is for, in the person's words.
    label      TEXT,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    -- NULL: does not expire.
    expires_at TIMESTAMPTZ,
    revoked_at TIMESTAMPTZ
);

CREATE INDEX credentials_by_user ON credentials (user_id);
