-- Threads the user asked to delete once their branch's pull request is merged: a row each.
CREATE TABLE delete_when_merged (
    thread_id TEXT PRIMARY KEY REFERENCES threads(id) ON DELETE CASCADE
);
