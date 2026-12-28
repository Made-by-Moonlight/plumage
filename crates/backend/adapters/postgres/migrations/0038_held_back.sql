ALTER TABLE items ADD COLUMN held_back_by TEXT NOT NULL DEFAULT '';

UPDATE items SET needs_person = FALSE, given_up_by = ''
WHERE needs_person = TRUE
    AND state = 'open'
    AND withdrawn_by IS NULL
    AND given_up_by <> ''
    AND NOT EXISTS (SELECT 1 FROM questions
        WHERE questions.item = items.name AND questions.settled_at IS NULL)
    AND NOT EXISTS (SELECT 1 FROM item_progress
        WHERE item_progress.item = items.name
            AND item_progress.done LIKE 'Gave this item back%'
            AND item_progress.done NOT LIKE 'Gave this item back, because it changes most of the same files as work in progress:%')
    AND (SELECT COUNT(DISTINCT item_progress.plume) FROM item_progress
        WHERE item_progress.item = items.name
            AND item_progress.done LIKE 'Gave this item back, because it changes most of the same files as work in progress:%')
        >= LENGTH(TRIM(given_up_by)) - LENGTH(REPLACE(TRIM(given_up_by), ' ', '')) + 1;
