CREATE TABLE projects (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    path TEXT NOT NULL UNIQUE,
    metadata TEXT NOT NULL DEFAULT '{}',
    created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
    updated_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
) STRICT;

CREATE TABLE project_paths (
    project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    path TEXT NOT NULL UNIQUE,
    git_remote TEXT,
    git_branch TEXT,
    PRIMARY KEY (project_id, path)
) STRICT;

CREATE TABLE documents (
    id TEXT PRIMARY KEY,
    project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    title TEXT NOT NULL,
    title_key TEXT NOT NULL,
    body TEXT NOT NULL,
    kind TEXT NOT NULL,
    status TEXT NOT NULL,
    favorite INTEGER NOT NULL CHECK (favorite IN (0, 1)),
    metadata TEXT NOT NULL,
    tags_text TEXT NOT NULL,
    revision INTEGER NOT NULL CHECK (revision > 0),
    created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
    updated_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
    deleted_at TEXT
) STRICT;

CREATE INDEX documents_project_active ON documents (project_id, deleted_at, updated_at DESC);
CREATE INDEX documents_title ON documents (project_id, title_key) WHERE deleted_at IS NULL;

CREATE TABLE document_versions (
    document_id TEXT NOT NULL REFERENCES documents(id) ON DELETE CASCADE,
    revision INTEGER NOT NULL,
    snapshot TEXT NOT NULL,
    action TEXT NOT NULL,
    PRIMARY KEY (document_id, revision)
) STRICT;

CREATE TABLE document_tags (
    document_id TEXT NOT NULL REFERENCES documents(id) ON DELETE CASCADE,
    tag_key TEXT NOT NULL,
    tag TEXT NOT NULL,
    PRIMARY KEY (document_id, tag_key)
) STRICT;

CREATE INDEX document_tag_key ON document_tags (tag_key, document_id);

CREATE TABLE document_links (
    document_id TEXT NOT NULL REFERENCES documents(id) ON DELETE CASCADE,
    target_id TEXT NOT NULL REFERENCES documents(id) ON DELETE CASCADE,
    PRIMARY KEY (document_id, target_id),
    CHECK (document_id <> target_id)
) STRICT;

CREATE INDEX document_links_target ON document_links (target_id, document_id);

CREATE TABLE document_mentions (
    document_id TEXT NOT NULL REFERENCES documents(id) ON DELETE CASCADE,
    target_key TEXT NOT NULL,
    label TEXT NOT NULL,
    PRIMARY KEY (document_id, target_key)
) STRICT;

CREATE INDEX document_mentions_target ON document_mentions (target_key, document_id);

CREATE VIRTUAL TABLE document_search USING fts5(title, body, tags, tokenize = 'unicode61 remove_diacritics 2');

CREATE TRIGGER documents_search_insert AFTER INSERT ON documents WHEN new.deleted_at IS NULL
BEGIN
    INSERT INTO document_search(rowid, title, body, tags)
    VALUES (new.rowid, new.title, new.body, new.tags_text);
END;

CREATE TRIGGER documents_search_update AFTER UPDATE OF title, body, tags_text, deleted_at ON documents
BEGIN
    DELETE FROM document_search WHERE rowid = old.rowid;
    INSERT INTO document_search(rowid, title, body, tags)
    SELECT new.rowid, new.title, new.body, new.tags_text WHERE new.deleted_at IS NULL;
END;

CREATE TRIGGER documents_search_delete AFTER DELETE ON documents
BEGIN
    DELETE FROM document_search WHERE rowid = old.rowid;
END;

CREATE TABLE settings (
    name TEXT PRIMARY KEY,
    data TEXT NOT NULL
) STRICT;
