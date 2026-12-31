ALTER TABLE task_runs ADD COLUMN start_input TEXT;
ALTER TABLE task_runs ADD COLUMN finish_input TEXT;
ALTER TABLE task_runs ADD COLUMN heartbeat_at TEXT;
ALTER TABLE task_runs ADD COLUMN session_required INTEGER NOT NULL DEFAULT 0;
UPDATE task_runs SET session_required = 1 WHERE todo_id IS NOT NULL;

CREATE TABLE todo_leases (
    todo_id TEXT PRIMARY KEY REFERENCES entries(id) ON DELETE CASCADE,
    task_id TEXT NOT NULL UNIQUE REFERENCES task_runs(id) ON DELETE CASCADE,
    session_id TEXT NOT NULL,
    expires_at INTEGER NOT NULL
) STRICT;

CREATE TABLE task_pull_requests (
    task_id TEXT NOT NULL REFERENCES task_runs(id) ON DELETE CASCADE,
    session_id TEXT NOT NULL,
    url TEXT NOT NULL,
    state TEXT NOT NULL DEFAULT 'open' CHECK (state IN ('open', 'merged', 'closed', 'deployed')),
    PRIMARY KEY (task_id, session_id, url)
) STRICT;

INSERT INTO todo_leases (todo_id, task_id, session_id, expires_at)
SELECT r.todo_id, r.id, r.session_id, unixepoch() + 3600
FROM task_runs r
WHERE r.finished_at IS NULL AND r.todo_id IS NOT NULL AND r.id = (
    SELECT other.id FROM task_runs other
    WHERE other.todo_id = r.todo_id AND other.finished_at IS NULL
    ORDER BY other.started_at DESC, other.rowid DESC LIMIT 1
);

CREATE TABLE work_areas (
    id TEXT PRIMARY KEY,
    project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    name TEXT NOT NULL,
    name_key TEXT NOT NULL,
    description TEXT NOT NULL,
    assignee_label TEXT NOT NULL,
    UNIQUE(project_id, name_key)
) STRICT;
