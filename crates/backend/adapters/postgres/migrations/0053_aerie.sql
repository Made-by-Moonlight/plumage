CREATE TABLE aerie_off (
    project TEXT NOT NULL REFERENCES projects (id),
    kind TEXT NOT NULL,
    PRIMARY KEY (project, kind)
);

CREATE TABLE aerie_acts (
    id BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    project TEXT NOT NULL REFERENCES projects (id),
    kind TEXT NOT NULL,
    at BIGINT NOT NULL,
    woken_by TEXT NOT NULL,
    did TEXT NOT NULL,
    why TEXT NOT NULL
);

CREATE INDEX aerie_acts_by_project ON aerie_acts (project, id);
