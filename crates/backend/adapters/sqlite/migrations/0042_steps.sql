ALTER TABLE item_usage ADD COLUMN ended_at INTEGER;
ALTER TABLE design_usage ADD COLUMN ended_at INTEGER;

CREATE TABLE item_steps (
    seq INTEGER PRIMARY KEY AUTOINCREMENT,
    item TEXT NOT NULL,
    kind TEXT NOT NULL,
    started_at INTEGER NOT NULL,
    ended_at INTEGER
);

CREATE INDEX item_steps_by_item ON item_steps (item, started_at);
