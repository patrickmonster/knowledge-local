ALTER TABLE ai_chats ADD COLUMN pinned INTEGER NOT NULL DEFAULT 0 CHECK (pinned IN (0, 1));
-- Earlier turns have no individual timestamps.
ALTER TABLE ai_turns ADD COLUMN asked_at TEXT;
ALTER TABLE ai_turns ADD COLUMN answered_at TEXT;
