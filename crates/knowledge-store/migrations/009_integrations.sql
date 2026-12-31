CREATE TABLE project_repositories (
    project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    repository TEXT NOT NULL,
    PRIMARY KEY(project_id, repository)
) STRICT;

CREATE TABLE upstreams (
    project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    upstream_id TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    CHECK(project_id <> upstream_id),
    PRIMARY KEY(project_id, upstream_id)
) STRICT;

CREATE TABLE activity (
    project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    day TEXT NOT NULL DEFAULT (date('now','localtime')),
    tool TEXT NOT NULL,
    document_id TEXT NOT NULL DEFAULT '',
    calls INTEGER NOT NULL DEFAULT 1,
    PRIMARY KEY(project_id, day, tool, document_id)
) STRICT;

CREATE TABLE imported_records (
    project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    original_id TEXT NOT NULL,
    local_id TEXT NOT NULL,
    PRIMARY KEY(project_id, original_id)
) STRICT;

CREATE TABLE github_issues (
    project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    url TEXT NOT NULL,
    entry_id TEXT NOT NULL REFERENCES entries(id) ON DELETE CASCADE,
    PRIMARY KEY(project_id, url)
) STRICT;

CREATE INDEX document_merge_match ON documents(project_id,kind,title);
CREATE INDEX entry_merge_match ON entries(project_id,kind,title);
