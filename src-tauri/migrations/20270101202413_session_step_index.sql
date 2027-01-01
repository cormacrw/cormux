-- A thread's session steps (where each of its conversations begins) are read on every page of
-- its transcript and on its first streamed event after launch. Without an index that meant
-- reading and parsing every tool row of the thread for the few it holds: 15 ms on an 18,000-row
-- thread, for one row. Its WHERE clause must match `session_steps` in
-- src/transcript/store.rs word for word, or SQLite won't use it. `json_valid` guards the rows
-- that aren't JSON, which would otherwise fail to insert.
CREATE INDEX IF NOT EXISTS thread_events_session_steps ON thread_events (thread_id, seq)
    WHERE kind = 'tool'
        AND CASE WHEN json_valid(payload) THEN json_extract(payload, '$.step.kind') END
            IN ('sessionStarted', 'sessionResumed');
