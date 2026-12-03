-- Names in addresses (decision 0010): `/<organisation>/<project>`.
--
-- An organisation's address is its own among all organisations. A
-- project's is its own among the projects of its organisation.
--
-- The address is worked out from the name by the server
-- (`tramed_api::address`). The expression below does the same for the rows
-- that exist already. Where the result is empty, too long, kept for
-- Tramed's own pages or already taken, the row's number is added.

CREATE FUNCTION pg_temp.address_of(name TEXT) RETURNS TEXT LANGUAGE sql IMMUTABLE AS $$
    SELECT btrim(regexp_replace(
        replace(replace(replace(
            translate(lower(name),
                'àáâãäåāăąçćčďđèéêëēėęěğìíîïīįıłľñńňòóôõöøōőřśšşťţùúûüūůűųýÿźżž',
                'aaaaaaaaacccddeeeeeeeegiiiiiiillnnnoooooooorssstuuuuuuuuuyyzzz'),
            'æ', 'ae'), 'œ', 'oe'), 'ß', 'ss'),
        '[^a-z0-9]+', '-', 'g'), '-')
$$;

ALTER TABLE organisations ADD COLUMN address TEXT;

UPDATE organisations SET address = pg_temp.address_of(name);
UPDATE organisations o SET address = btrim(left(o.address, 20) || '-' || o.id, '-')
WHERE o.address = ''
   OR length(o.address) > 40
   OR o.address IN (
        'about', 'account', 'admin', 'api', 'app', 'assets', 'blog', 'docs', 'help',
        'invite', 'join', 'legal', 'login', 'logout', 'new', 'organisations',
        'organizations', 'pricing', 'privacy', 'projects', 'sample', 'security',
        'settings', 'sign-in', 'sign-out', 'signup', 'status', 'terms', 'tramed', 'v1')
   OR EXISTS (SELECT 1 FROM organisations earlier
              WHERE earlier.address = o.address AND earlier.id < o.id);

ALTER TABLE organisations
    ALTER COLUMN address SET NOT NULL,
    ADD CONSTRAINT organisations_address_shape
        CHECK (address ~ '^[a-z0-9]+(-[a-z0-9]+)*$' AND length(address) <= 40),
    ADD CONSTRAINT organisations_address_unique UNIQUE (address);

-- A project's name and address. Not a fact: a project can be renamed, and
-- `projects` is append-only. The name written in `projects` is the one the
-- project was created with and is no longer read.
CREATE TABLE project_names (
    project      BIGINT PRIMARY KEY REFERENCES projects (id),
    organisation BIGINT NOT NULL REFERENCES organisations (id),
    name         TEXT NOT NULL CHECK (btrim(name) <> ''),
    address      TEXT NOT NULL
        CHECK (address ~ '^[a-z0-9]+(-[a-z0-9]+)*$' AND length(address) <= 40),
    CONSTRAINT project_names_address_unique UNIQUE (organisation, address)
);

INSERT INTO project_names (project, organisation, name, address)
SELECT p.id, p.organisation, p.name,
       CASE WHEN a.address = ''
              OR length(a.address) > 40
              OR a.address IN ('new', 'people', 'projects', 'settings')
              OR EXISTS (SELECT 1 FROM projects earlier
                         WHERE earlier.organisation = p.organisation
                           AND earlier.id < p.id
                           AND pg_temp.address_of(earlier.name) = a.address)
            THEN btrim(left(a.address, 20) || '-' || p.id, '-')
            ELSE a.address
       END
FROM projects p, LATERAL (SELECT pg_temp.address_of(p.name) AS address) a
WHERE p.organisation IS NOT NULL;
