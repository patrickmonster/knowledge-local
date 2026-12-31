ALTER TABLE ai_turns ADD COLUMN interruption TEXT CHECK (interruption IN ('timeout', 'error'));
