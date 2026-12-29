ALTER TABLE item_usage ADD COLUMN ended_at BIGINT;
ALTER TABLE design_usage ADD COLUMN ended_at BIGINT;

CREATE TABLE item_steps (
    item TEXT NOT NULL,
    kind TEXT NOT NULL,
    started_at BIGINT NOT NULL,
    ended_at BIGINT,
    PRIMARY KEY (item, started_at, kind)
);
