CREATE TABLE retrieval_task_queries (
    task_id TEXT PRIMARY KEY REFERENCES task_runs(id) ON DELETE CASCADE,
    query TEXT NOT NULL
) STRICT;

-- Remove retained queries from databases that previously only hid them upon opt-out.
UPDATE search_events SET query=NULL
WHERE query IS NOT NULL AND NOT EXISTS (
    SELECT 1 FROM settings WHERE name='global' AND json_type(data,'$.search_log_queries')='true'
);
DELETE FROM retrieval_settings WHERE kind='monitor' AND NOT EXISTS (
    SELECT 1 FROM settings WHERE name='global' AND json_type(data,'$.search_log_queries')='true'
);
DELETE FROM retrieval_runs WHERE NOT EXISTS (
    SELECT 1 FROM settings WHERE name='global' AND json_type(data,'$.search_log_queries')='true'
);
