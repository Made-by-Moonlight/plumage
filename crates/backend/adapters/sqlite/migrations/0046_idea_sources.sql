CREATE TABLE idea_sources (
    project TEXT PRIMARY KEY REFERENCES projects (id),
    owner TEXT NOT NULL,
    repo TEXT NOT NULL,
    people TEXT NOT NULL,
    connected_at INTEGER NOT NULL,
    tag TEXT
) STRICT;

CREATE TABLE ideas (
    project TEXT NOT NULL REFERENCES projects (id),
    number INTEGER NOT NULL,
    level TEXT NOT NULL,
    level_at INTEGER NOT NULL,
    vouched_title TEXT,
    vouched_body TEXT,
    held INTEGER NOT NULL,
    sent INTEGER NOT NULL,
    work TEXT,
    told TEXT NOT NULL,
    blocked_by TEXT NOT NULL,
    PRIMARY KEY (project, number)
) STRICT;
