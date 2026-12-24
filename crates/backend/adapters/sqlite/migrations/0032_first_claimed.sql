ALTER TABLE items ADD COLUMN first_claimed_at INTEGER;

UPDATE items SET first_claimed_at = (SELECT MIN(started_at) FROM item_usage WHERE item_usage.item = items.name);
