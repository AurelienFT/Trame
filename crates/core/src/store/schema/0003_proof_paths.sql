-- Schema version 3: the files and directories a proof depends on. A later
-- commit that changes one of them reopens the criterion.

CREATE TABLE proof_paths (
    proof INTEGER NOT NULL REFERENCES proofs (id),
    path  TEXT NOT NULL CHECK (length(path) > 0
                               AND path NOT LIKE '/%'
                               AND path NOT LIKE '%/'),
    PRIMARY KEY (proof, path)
) STRICT, WITHOUT ROWID;

CREATE TRIGGER proof_paths_no_update BEFORE UPDATE ON proof_paths
BEGIN SELECT RAISE (ABORT, 'facts are append-only'); END;
CREATE TRIGGER proof_paths_no_delete BEFORE DELETE ON proof_paths
BEGIN SELECT RAISE (ABORT, 'facts are append-only'); END;
