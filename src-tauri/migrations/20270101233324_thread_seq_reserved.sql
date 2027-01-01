-- The highest transcript seq the thread may have handed out. Seqs stream to the webview and the
-- phone before their rows commit (streamed chunks commit in batches), so a batch lost to a
-- crash would otherwise leave them to be handed out again after relaunch, and a reader that saw
-- them would skip the rows saved under them. The store reserves seqs a block at a time, durably,
-- before handing any out, and numbers from past this after a relaunch.
ALTER TABLE threads ADD COLUMN seq_reserved INTEGER NOT NULL DEFAULT 0;
