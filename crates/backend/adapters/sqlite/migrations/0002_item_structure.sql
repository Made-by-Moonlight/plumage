ALTER TABLE items ADD COLUMN outcome TEXT;
ALTER TABLE items ADD COLUMN why TEXT;
ALTER TABLE items ADD COLUMN repo TEXT;
ALTER TABLE items ADD COLUMN base_commit TEXT;
ALTER TABLE items ADD COLUMN paths TEXT NOT NULL DEFAULT '';
ALTER TABLE items ADD COLUMN out_of_scope TEXT NOT NULL DEFAULT '';
ALTER TABLE items ADD COLUMN checks TEXT NOT NULL DEFAULT '';
ALTER TABLE items ADD COLUMN judge TEXT NOT NULL DEFAULT '';
ALTER TABLE items ADD COLUMN parent TEXT;
ALTER TABLE items ADD COLUMN needs TEXT NOT NULL DEFAULT '';
ALTER TABLE items ADD COLUMN reworks TEXT;
ALTER TABLE items ADD COLUMN decision TEXT;
ALTER TABLE items ADD COLUMN result_summary TEXT;
ALTER TABLE items ADD COLUMN result_commit TEXT;
ALTER TABLE items ADD COLUMN result_check_output TEXT;

CREATE TABLE item_progress (
    item TEXT NOT NULL REFERENCES items (name),
    revision INTEGER NOT NULL,
    plume TEXT NOT NULL,
    logged_at INTEGER NOT NULL,
    done TEXT NOT NULL,
    learned TEXT,
    remaining TEXT,
    branch TEXT,
    commit_id TEXT,
    PRIMARY KEY (item, revision)
) STRICT;
