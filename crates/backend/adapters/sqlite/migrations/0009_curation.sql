ALTER TABLE items ADD COLUMN withdrawn_by TEXT;
ALTER TABLE items ADD COLUMN withdrawn_at INTEGER;
ALTER TABLE items ADD COLUMN withdrawn_reason TEXT;
ALTER TABLE items ADD COLUMN claimed_before INTEGER NOT NULL DEFAULT 0;

UPDATE items SET claimed_before = 1
WHERE state <> 'open'
    OR plume IS NOT NULL
    OR built_by <> ''
    OR given_up_by <> ''
    OR result_summary IS NOT NULL
    OR EXISTS (SELECT 1 FROM item_progress WHERE item_progress.item = items.name)
    OR EXISTS (SELECT 1 FROM questions WHERE questions.item = items.name)
    OR EXISTS (SELECT 1 FROM item_check_runs WHERE item_check_runs.item = items.name);

CREATE TABLE item_edits (
    item TEXT NOT NULL REFERENCES items (name),
    number INTEGER NOT NULL,
    position INTEGER NOT NULL,
    by_name TEXT NOT NULL,
    at INTEGER NOT NULL,
    field TEXT NOT NULL,
    was TEXT NOT NULL,
    PRIMARY KEY (item, number, position)
) STRICT;
