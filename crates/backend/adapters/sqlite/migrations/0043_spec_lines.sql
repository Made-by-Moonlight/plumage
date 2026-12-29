CREATE TABLE spec_wordings (
    work TEXT NOT NULL,
    line INTEGER NOT NULL,
    position INTEGER NOT NULL,
    by_name TEXT NOT NULL,
    at INTEGER NOT NULL,
    text TEXT NOT NULL,
    cause_kind TEXT NOT NULL,
    cause_name TEXT NOT NULL,
    PRIMARY KEY (work, line, position)
);
