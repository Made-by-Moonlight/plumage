ALTER TABLE items ADD COLUMN worked_ms BIGINT NOT NULL DEFAULT 0;

UPDATE items SET first_claimed_at = COALESCE(first_claimed_at, claimed_at) WHERE state = 'claimed';
