CREATE TABLE item_small_differences (
    item TEXT NOT NULL REFERENCES items (name),
    position INTEGER NOT NULL,
    screen TEXT NOT NULL,
    what TEXT NOT NULL,
    PRIMARY KEY (item, position)
) STRICT;
