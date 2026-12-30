CREATE TABLE entries (
    id TEXT PRIMARY KEY,
    project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    kind TEXT NOT NULL CHECK (kind IN ('rule', 'skill', 'memory', 'prompt', 'todo', 'issue', 'decision', 'task')),
    title TEXT NOT NULL,
    body TEXT NOT NULL,
    status TEXT NOT NULL,
    metadata TEXT NOT NULL DEFAULT '{}',
    revision INTEGER NOT NULL DEFAULT 1 CHECK (revision > 0),
    created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
    updated_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
) STRICT;

CREATE INDEX entries_by_project_kind ON entries (project_id, kind, status, updated_at DESC);

CREATE TABLE entry_versions (
    entry_id TEXT NOT NULL REFERENCES entries(id) ON DELETE CASCADE,
    revision INTEGER NOT NULL,
    snapshot TEXT NOT NULL,
    PRIMARY KEY (entry_id, revision)
) STRICT;

CREATE TABLE task_runs (
    id TEXT PRIMARY KEY REFERENCES entries(id) ON DELETE CASCADE,
    project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    request_key TEXT,
    branch TEXT,
    worktree TEXT,
    session_id TEXT NOT NULL,
    paths TEXT NOT NULL DEFAULT '[]',
    graph_nodes TEXT NOT NULL DEFAULT '[]',
    todo_id TEXT REFERENCES entries(id) ON DELETE SET NULL,
    started_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
    finished_at TEXT,
    UNIQUE (project_id, request_key)
) STRICT;

CREATE TABLE task_events (
    sequence INTEGER PRIMARY KEY,
    task_id TEXT NOT NULL REFERENCES task_runs(id) ON DELETE CASCADE,
    action TEXT NOT NULL,
    detail TEXT NOT NULL,
    created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
) STRICT;

CREATE INDEX task_events_by_id ON task_events (task_id, sequence);
