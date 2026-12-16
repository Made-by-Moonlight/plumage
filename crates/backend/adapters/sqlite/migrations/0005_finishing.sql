ALTER TABLE items ADD COLUMN built_by TEXT NOT NULL DEFAULT '';
ALTER TABLE items ADD COLUMN needs_person INTEGER NOT NULL DEFAULT 0;
ALTER TABLE items ADD COLUMN failed_tries INTEGER NOT NULL DEFAULT 0;
ALTER TABLE items ADD COLUMN verdict TEXT CHECK (verdict IN ('pass', 'fail'));
ALTER TABLE items ADD COLUMN result_by TEXT;
ALTER TABLE items ADD COLUMN result_checked_at INTEGER;

CREATE TABLE item_check_runs (
    item TEXT NOT NULL REFERENCES items (name),
    position INTEGER NOT NULL,
    command TEXT NOT NULL,
    passed INTEGER NOT NULL,
    output TEXT,
    PRIMARY KEY (item, position)
) STRICT;
