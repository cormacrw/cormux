-- Each version of a file an agent showed in a reply, as copied into the media folder. A reply
-- shows the version that was there when it was written, even after the file is overwritten or
-- its worktree is gone.
CREATE TABLE media_versions (
    -- The file as the reply referenced it, made absolute against the worktree.
    source TEXT NOT NULL,
    modified_ms INTEGER NOT NULL,
    size INTEGER NOT NULL,
    -- The copy in the media folder.
    stored TEXT NOT NULL,
    PRIMARY KEY (source, modified_ms, size)
);
