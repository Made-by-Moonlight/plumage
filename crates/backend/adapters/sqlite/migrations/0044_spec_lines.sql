CREATE TABLE spec_wordings (
    project TEXT NOT NULL,
    work TEXT NOT NULL,
    line INTEGER NOT NULL,
    position INTEGER NOT NULL,
    by_name TEXT NOT NULL,
    at INTEGER NOT NULL,
    text TEXT NOT NULL,
    cause_kind TEXT NOT NULL,
    cause_name TEXT NOT NULL,
    PRIMARY KEY (project, work, line, position)
);

CREATE TABLE spec_built_differently (
    project TEXT NOT NULL,
    work TEXT NOT NULL,
    line INTEGER NOT NULL,
    item TEXT NOT NULL,
    by_name TEXT NOT NULL,
    at INTEGER NOT NULL,
    how TEXT NOT NULL,
    settled_kind TEXT NOT NULL,
    settled_name TEXT NOT NULL,
    PRIMARY KEY (project, work, line, item)
);
