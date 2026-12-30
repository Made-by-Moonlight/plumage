CREATE TABLE item_small_differences (
    item TEXT NOT NULL REFERENCES items (name),
    position BIGINT NOT NULL,
    screen TEXT NOT NULL,
    what TEXT NOT NULL,
    PRIMARY KEY (item, position)
);
