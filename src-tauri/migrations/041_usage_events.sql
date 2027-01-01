-- The usage log: one row per thing that happened (a turn ended, a thread was created, an approval
-- answered), with what it was about as JSON. Never prompt or reply text, file paths, commands or
-- tool arguments. No foreign keys: a row outlives the thread it was about.
CREATE TABLE usage_events (
    id TEXT PRIMARY KEY,
    at_ms INTEGER NOT NULL,
    kind TEXT NOT NULL,
    thread_id TEXT,
    data TEXT NOT NULL
);

CREATE INDEX usage_events_at ON usage_events (at_ms);
