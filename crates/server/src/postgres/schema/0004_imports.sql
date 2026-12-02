-- A project that started in a local database and was moved here whole
-- (decision 0006, pull request 12).
--
-- Its facts keep the numbers, the authors and the dates they had. They did
-- not come in through the API, where the server dates each fact and takes
-- its author from the caller's credential, so the project says so: who
-- moved it here, and when. Approvals are never moved.
CREATE TABLE project_imports (
    project     BIGINT PRIMARY KEY REFERENCES projects (id),
    imported_by TEXT NOT NULL CHECK (btrim(imported_by) <> ''),
    imported_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE TRIGGER project_imports_no_change BEFORE UPDATE OR DELETE ON project_imports
FOR EACH ROW EXECUTE FUNCTION facts_are_append_only();
CREATE TRIGGER project_imports_no_truncate BEFORE TRUNCATE ON project_imports
FOR EACH STATEMENT EXECUTE FUNCTION facts_are_append_only();
