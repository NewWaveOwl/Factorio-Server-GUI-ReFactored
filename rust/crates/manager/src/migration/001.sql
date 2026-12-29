-- The staged database keeps the original Go rows, including soft deletions.
-- These proposals are deliberately separate from any runtime authorization.
CREATE TABLE import_history (
    version INTEGER PRIMARY KEY,
    source_sha256 TEXT NOT NULL,
    allow_bootstrap INTEGER NOT NULL CHECK (allow_bootstrap = 0),
    activated INTEGER NOT NULL CHECK (activated = 0)
);
CREATE TABLE proposed_memberships (
    user_id INTEGER NOT NULL REFERENCES users(id),
    server_id TEXT NOT NULL,
    proposed_role TEXT NOT NULL CHECK (proposed_role IN ('owner','admin','viewer')),
    PRIMARY KEY(user_id,server_id)
);
