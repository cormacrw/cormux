-- The pull request GitHub merged from the workspace's branch, once Cormux has seen it merge; cleared
-- when the workspace checks out another branch.
ALTER TABLE workspaces ADD COLUMN merged_pr_number INTEGER;
