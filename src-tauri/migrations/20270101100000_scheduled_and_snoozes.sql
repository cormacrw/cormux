-- What a thread's agent asked to be woken for: a timer, or a shell check repeated until it
-- passes. A row stays until its wakeup is delivered to the thread or it is cancelled.
CREATE TABLE scheduled (
    id TEXT PRIMARY KEY,
    thread_id TEXT NOT NULL REFERENCES threads(id) ON DELETE CASCADE,
    kind TEXT NOT NULL,
    note TEXT NOT NULL,
    -- A timer's time, or a watch's next check, in Unix milliseconds.
    due_at_ms INTEGER NOT NULL,
    command TEXT,
    every_secs INTEGER,
    until_condition TEXT,
    expires_at_ms INTEGER,
    checks INTEGER NOT NULL DEFAULT 0,
    last_checked_at_ms INTEGER,
    last_exit INTEGER,
    -- The first check's output, which `outputChanges` compares against.
    baseline_output TEXT,
    last_output TEXT,
    -- Set once it has gone off; the wakeup then waits for the thread to be idle.
    fired TEXT,
    created_at_ms INTEGER NOT NULL
);
CREATE INDEX scheduled_thread ON scheduled(thread_id);

-- Threads put away until later, by their workspace's id.
CREATE TABLE snoozes (
    id TEXT PRIMARY KEY,
    until_ms INTEGER NOT NULL
);
