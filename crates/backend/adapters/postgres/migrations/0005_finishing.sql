ALTER TABLE items ADD COLUMN built_by TEXT NOT NULL DEFAULT '';
ALTER TABLE items ADD COLUMN needs_person BOOLEAN NOT NULL DEFAULT FALSE;
ALTER TABLE items ADD COLUMN failed_tries BIGINT NOT NULL DEFAULT 0;
ALTER TABLE items ADD COLUMN verdict TEXT CHECK (verdict IN ('pass', 'fail'));
ALTER TABLE items ADD COLUMN result_by TEXT;
ALTER TABLE items ADD COLUMN result_checked_at BIGINT;

CREATE TABLE item_check_runs (
    item TEXT NOT NULL REFERENCES items (name),
    position BIGINT NOT NULL,
    command TEXT NOT NULL,
    passed BOOLEAN NOT NULL,
    output TEXT,
    PRIMARY KEY (item, position)
);
