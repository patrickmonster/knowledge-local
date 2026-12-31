CREATE TABLE retrieval_concepts (
    document_id TEXT PRIMARY KEY REFERENCES documents(id) ON DELETE CASCADE,
    revision INTEGER NOT NULL,
    concepts TEXT NOT NULL CHECK(json_valid(concepts)),
    relations TEXT NOT NULL CHECK(json_valid(relations))
) STRICT;

CREATE TABLE retrieval_runs (
    id TEXT PRIMARY KEY,
    project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    result TEXT NOT NULL CHECK(json_valid(result)),
    created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now'))
) STRICT;
CREATE INDEX retrieval_runs_project ON retrieval_runs(project_id, created_at DESC);

CREATE TABLE retrieval_settings (
    project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    kind TEXT NOT NULL,
    data TEXT NOT NULL CHECK(json_valid(data)),
    PRIMARY KEY(project_id, kind)
) STRICT;

CREATE TABLE retrieval_feedback_documents (
    search_id TEXT NOT NULL REFERENCES search_events(id) ON DELETE CASCADE,
    document_id TEXT NOT NULL REFERENCES documents(id) ON DELETE CASCADE,
    revision INTEGER NOT NULL,
    PRIMARY KEY(search_id, document_id)
) STRICT;
