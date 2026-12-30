ALTER TABLE items ADD COLUMN result_judged BOOLEAN NOT NULL DEFAULT FALSE;
ALTER TABLE items ADD COLUMN result_other TEXT;

CREATE TABLE item_point_results (
    item TEXT NOT NULL REFERENCES items (name),
    point BIGINT NOT NULL,
    passed BOOLEAN NOT NULL,
    wrong TEXT,
    to_do TEXT,
    PRIMARY KEY (item, point)
);
