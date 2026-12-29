ALTER TABLE item_usage ADD COLUMN ended_at BIGINT;
ALTER TABLE design_usage ADD COLUMN ended_at BIGINT;

CREATE TABLE item_steps (
    seq BIGSERIAL PRIMARY KEY,
    item TEXT NOT NULL,
    kind TEXT NOT NULL,
    started_at BIGINT NOT NULL,
    ended_at BIGINT
);

CREATE INDEX item_steps_by_item ON item_steps (item, started_at);
