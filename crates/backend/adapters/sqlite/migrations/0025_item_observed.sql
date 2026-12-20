CREATE TABLE item_observed (
    item TEXT PRIMARY KEY NOT NULL,
    plume TEXT NOT NULL,
    reported_at INTEGER NOT NULL,
    phase TEXT NOT NULL,
    line TEXT NOT NULL,
    issue TEXT
);
