ALTER TABLE items ADD COLUMN worked_ms INTEGER;

UPDATE items SET worked_ms = 0 WHERE claimed_before = 0;

UPDATE items SET first_claimed_at = COALESCE(first_claimed_at, claimed_at) WHERE state = 'claimed';
