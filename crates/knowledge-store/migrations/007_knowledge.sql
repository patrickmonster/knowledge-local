ALTER TABLE document_links ADD COLUMN relation TEXT NOT NULL DEFAULT 'related'
    CHECK (relation IN ('related','supersedes','implements','cites'));

CREATE TABLE document_reviews (
    document_id TEXT NOT NULL REFERENCES documents(id) ON DELETE CASCADE,
    revision INTEGER NOT NULL,
    outcome TEXT NOT NULL CHECK (outcome IN ('approve','reject')),
    reason TEXT NOT NULL,
    reviewed_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now')),
    PRIMARY KEY (document_id, revision)
) STRICT;

CREATE TABLE document_rechecks (
    document_id TEXT PRIMARY KEY REFERENCES documents(id) ON DELETE CASCADE,
    assignee TEXT NOT NULL,
    interval_days INTEGER NOT NULL CHECK (interval_days BETWEEN 1 AND 3650),
    next_due TEXT NOT NULL
) STRICT;

CREATE TABLE document_confirmations (
    id INTEGER PRIMARY KEY,
    document_id TEXT NOT NULL REFERENCES documents(id) ON DELETE CASCADE,
    revision INTEGER NOT NULL,
    assignee TEXT NOT NULL,
    note TEXT NOT NULL,
    confirmed_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now'))
) STRICT;

CREATE TABLE attachments (
    id TEXT PRIMARY KEY,
    document_id TEXT REFERENCES documents(id) ON DELETE CASCADE,
    issue_id TEXT REFERENCES entries(id) ON DELETE CASCADE,
    name TEXT NOT NULL,
    mime TEXT NOT NULL,
    data BLOB NOT NULL,
    extracted_text TEXT,
    created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now')),
    CHECK ((document_id IS NULL) <> (issue_id IS NULL))
) STRICT;
CREATE INDEX attachments_document ON attachments(document_id);
CREATE INDEX attachments_issue ON attachments(issue_id);

CREATE TRIGGER document_recheck_reset AFTER UPDATE OF revision ON documents
WHEN old.revision <> new.revision
BEGIN
    UPDATE document_rechecks
    SET next_due = datetime('now', '+' || interval_days || ' days')
    WHERE document_id = new.id;
END;
