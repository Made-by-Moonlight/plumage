CREATE TABLE project_gates (
    project TEXT NOT NULL REFERENCES projects (id),
    place INTEGER NOT NULL,
    gate TEXT NOT NULL,
    PRIMARY KEY (project, place)
) STRICT;

CREATE TABLE project_gate_changes (
    project TEXT NOT NULL REFERENCES projects (id),
    number INTEGER NOT NULL,
    by_name TEXT NOT NULL,
    at INTEGER NOT NULL,
    what TEXT NOT NULL,
    PRIMARY KEY (project, number)
) STRICT;

ALTER TABLE items ADD COLUMN merge_gate TEXT;
