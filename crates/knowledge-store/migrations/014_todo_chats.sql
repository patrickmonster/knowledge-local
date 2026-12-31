-- Local navigation only. Neither entry metadata nor project exports contain chat references.
CREATE TABLE todo_chats (
    todo_id TEXT NOT NULL REFERENCES entries(id) ON DELETE CASCADE,
    chat_id TEXT NOT NULL REFERENCES ai_chats(id) ON DELETE CASCADE,
    turn_seq INTEGER NOT NULL REFERENCES ai_turns(seq) ON DELETE CASCADE,
    PRIMARY KEY (todo_id, chat_id)
) STRICT;
CREATE INDEX todo_chats_chat ON todo_chats(chat_id);
