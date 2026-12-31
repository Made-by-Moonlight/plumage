CREATE TABLE aerie_wakes (
    project TEXT NOT NULL REFERENCES projects (id),
    key TEXT NOT NULL,
    at INTEGER NOT NULL,
    session INTEGER NOT NULL,
    PRIMARY KEY (project, key)
) STRICT;

CREATE TABLE aerie_limits (
    project TEXT NOT NULL PRIMARY KEY REFERENCES projects (id),
    wakes_a_day INTEGER NOT NULL
) STRICT;
