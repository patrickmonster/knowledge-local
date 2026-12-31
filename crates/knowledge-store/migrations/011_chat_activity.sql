ALTER TABLE ai_turns ADD COLUMN activities TEXT NOT NULL DEFAULT '[]'
    CHECK (json_valid(activities) AND json_type(activities) = 'array');
