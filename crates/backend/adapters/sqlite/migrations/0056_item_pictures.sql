CREATE TABLE item_pictures (
    item TEXT NOT NULL,
    path TEXT NOT NULL,
    at INTEGER NOT NULL,
    PRIMARY KEY (item, path)
) STRICT;
