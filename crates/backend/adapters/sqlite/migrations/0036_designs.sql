CREATE TABLE chat_designs (
    project TEXT NOT NULL REFERENCES projects (id),
    name TEXT NOT NULL,
    version INTEGER NOT NULL,
    by_name TEXT NOT NULL,
    at INTEGER NOT NULL,
    html TEXT NOT NULL,
    PRIMARY KEY (project, name, version)
) STRICT;
