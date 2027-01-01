-- The file in the media folder a repo shows as its thumbnail, or NULL for its letter badge.
ALTER TABLE repo_config ADD COLUMN thumbnail TEXT;
