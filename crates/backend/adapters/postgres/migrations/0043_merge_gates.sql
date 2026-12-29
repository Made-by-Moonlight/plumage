CREATE TABLE project_gates (
    project TEXT NOT NULL REFERENCES projects (id),
    place BIGINT NOT NULL,
    gate TEXT NOT NULL,
    PRIMARY KEY (project, place)
);

CREATE TABLE project_gate_changes (
    project TEXT NOT NULL REFERENCES projects (id),
    number BIGINT NOT NULL,
    by_name TEXT NOT NULL,
    at BIGINT NOT NULL,
    what TEXT NOT NULL,
    PRIMARY KEY (project, number)
);

ALTER TABLE items ADD COLUMN merge_gate TEXT;
