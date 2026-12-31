ALTER TABLE items ADD COLUMN worked_ms BIGINT;

UPDATE items SET worked_ms = 0 WHERE claimed_before = FALSE;

UPDATE items SET first_claimed_at = COALESCE(first_claimed_at, claimed_at) WHERE state = 'claimed';
