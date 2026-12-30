CREATE TABLE search_events (
    id TEXT PRIMARY KEY,
    project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    mode TEXT NOT NULL CHECK (mode IN ('keyword', 'semantic', 'hybrid', 'graph')),
    query TEXT,
    result_count INTEGER NOT NULL CHECK (result_count >= 0),
    elapsed_ms REAL NOT NULL CHECK (elapsed_ms >= 0),
    created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
) STRICT;

CREATE INDEX search_events_by_project ON search_events (project_id, elapsed_ms);

CREATE TABLE search_feedback (
    id TEXT PRIMARY KEY,
    search_id TEXT NOT NULL UNIQUE REFERENCES search_events(id) ON DELETE CASCADE,
    helpful INTEGER NOT NULL CHECK (helpful IN (0, 1)),
    body TEXT NOT NULL DEFAULT '',
    created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
    updated_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
) STRICT;
