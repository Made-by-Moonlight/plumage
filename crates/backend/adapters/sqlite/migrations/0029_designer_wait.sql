ALTER TABLE chat_work ADD COLUMN awaited_at INTEGER;
ALTER TABLE chat_work ADD COLUMN held_by TEXT;
ALTER TABLE chat_work ADD COLUMN held_since INTEGER;
ALTER TABLE chat_work ADD COLUMN held_until INTEGER;
