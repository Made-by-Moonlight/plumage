ALTER TABLE item_usage ADD COLUMN ended_at INTEGER;
ALTER TABLE design_usage ADD COLUMN ended_at INTEGER;

CREATE TABLE item_steps (
    item TEXT NOT NULL,
    kind TEXT NOT NULL,
    started_at INTEGER NOT NULL,
    ended_at INTEGER,
    PRIMARY KEY (item, started_at, kind)
);
