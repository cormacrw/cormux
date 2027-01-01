-- Code review went: review workspaces, branch reviews and their findings. A PR's review workspace
-- stays as a Lead one on the branch it checked out, its Reviewer as its Lead.
UPDATE workspaces SET kind = 'lead' WHERE kind = 'review';
UPDATE threads SET role = 'lead' WHERE role = 'reviewer';
DROP INDEX IF EXISTS findings_workspace_id;
DROP TABLE IF EXISTS findings;
DROP TABLE IF EXISTS review_state;
ALTER TABLE threads DROP COLUMN findings_batch;
DELETE FROM settings WHERE key = 'notifyReviewFinished';
