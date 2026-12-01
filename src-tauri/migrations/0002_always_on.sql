-- Folder sizes at each scan, for "What changed". Compact: only substantial entries.
CREATE TABLE snapshots (
    scan_id  INTEGER PRIMARY KEY REFERENCES scans (id) ON DELETE CASCADE,
    taken_at INTEGER NOT NULL,
    full     INTEGER NOT NULL,
    data     BLOB    NOT NULL
);
CREATE INDEX idx_snapshots_time ON snapshots (taken_at DESC);

-- Where a trashed item went, and which file it is, so it can be put back safely.
ALTER TABLE cleanup_items ADD COLUMN trashed_to TEXT;
ALTER TABLE cleanup_items ADD COLUMN identity TEXT;

CREATE TABLE alerts (
    id     INTEGER PRIMARY KEY AUTOINCREMENT,
    ts     INTEGER NOT NULL,
    kind   TEXT    NOT NULL,
    title  TEXT    NOT NULL,
    detail TEXT    NOT NULL,
    route  TEXT    NOT NULL
);
