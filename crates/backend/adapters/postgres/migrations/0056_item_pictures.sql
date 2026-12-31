CREATE TABLE item_pictures (
    item TEXT NOT NULL,
    path TEXT NOT NULL,
    at BIGINT NOT NULL,
    PRIMARY KEY (item, path)
);
