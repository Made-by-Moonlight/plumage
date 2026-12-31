CREATE TABLE aerie_off (
    project TEXT NOT NULL REFERENCES projects (id),
    kind TEXT NOT NULL,
    PRIMARY KEY (project, kind)
) STRICT;

CREATE TABLE aerie_acts (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    project TEXT NOT NULL REFERENCES projects (id),
    kind TEXT NOT NULL,
    at INTEGER NOT NULL,
    woken_by TEXT NOT NULL,
    did TEXT NOT NULL,
    why TEXT NOT NULL
) STRICT;

CREATE INDEX aerie_acts_by_project ON aerie_acts (project, id);
