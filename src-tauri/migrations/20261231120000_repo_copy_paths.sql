-- Folders cloned from the repo's main checkout into each new worktree before setup, one per line.
ALTER TABLE repo_config ADD COLUMN copy_paths TEXT NOT NULL DEFAULT '';
