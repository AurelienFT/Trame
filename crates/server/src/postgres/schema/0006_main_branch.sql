-- The branch that decides the state of a project's criteria (decision
-- 0007, pull request 13). Only a test run on it records proofs. A setting,
-- not a fact: it is kept with the project's name.
ALTER TABLE project_names
    ADD COLUMN main_branch TEXT NOT NULL DEFAULT 'main'
        CHECK (main_branch <> '' AND main_branch !~ '\s');
