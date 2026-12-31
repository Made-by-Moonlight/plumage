ALTER TABLE chat_work ADD COLUMN awaited_at BIGINT;
ALTER TABLE chat_work ADD COLUMN held_by TEXT;
ALTER TABLE chat_work ADD COLUMN held_since BIGINT;
ALTER TABLE chat_work ADD COLUMN held_until BIGINT;
