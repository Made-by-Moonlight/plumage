ALTER TABLE items ADD COLUMN result_judged INTEGER NOT NULL DEFAULT 0;
ALTER TABLE items ADD COLUMN result_other TEXT;

CREATE TABLE item_point_results (
    item TEXT NOT NULL REFERENCES items (name),
    point INTEGER NOT NULL,
    passed INTEGER NOT NULL,
    wrong TEXT,
    to_do TEXT,
    PRIMARY KEY (item, point)
) STRICT;
