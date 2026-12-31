CREATE TABLE ai_chats (
    id TEXT PRIMARY KEY,
    project_id TEXT REFERENCES projects(id) ON DELETE CASCADE,
    provider TEXT NOT NULL,
    title TEXT NOT NULL,
    updated_at TEXT NOT NULL
) STRICT;
CREATE INDEX ai_chats_recent ON ai_chats(project_id, updated_at DESC);

CREATE TABLE ai_turns (
    seq INTEGER PRIMARY KEY,
    chat_id TEXT NOT NULL REFERENCES ai_chats(id) ON DELETE CASCADE,
    request TEXT NOT NULL UNIQUE,
    question TEXT NOT NULL,
    excerpts TEXT NOT NULL CHECK (json_valid(excerpts)),
    answer TEXT NOT NULL
) STRICT;
CREATE INDEX ai_turns_order ON ai_turns(chat_id, seq);
