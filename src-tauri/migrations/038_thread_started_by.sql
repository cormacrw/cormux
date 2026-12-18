-- The thread that started this one through the create_thread tool, sub-thread or not. From here
-- parent_thread_id is only set for a sub-thread: one listed under its starter and reporting to
-- it. Every thread started before this was one.
ALTER TABLE threads ADD COLUMN started_by_thread_id TEXT;

UPDATE threads SET started_by_thread_id = parent_thread_id;

CREATE INDEX threads_started_by_thread_id ON threads (started_by_thread_id);
