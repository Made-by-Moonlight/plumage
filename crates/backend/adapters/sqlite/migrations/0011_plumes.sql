CREATE TABLE plumes (
    plume TEXT PRIMARY KEY NOT NULL,
    role TEXT NOT NULL,
    repos TEXT NOT NULL,
    tags TEXT NOT NULL,
    asked_at INTEGER NOT NULL
) STRICT;
