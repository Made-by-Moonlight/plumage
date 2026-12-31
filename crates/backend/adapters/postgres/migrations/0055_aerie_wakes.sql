CREATE TABLE aerie_wakes (
    project TEXT NOT NULL REFERENCES projects (id),
    key TEXT NOT NULL,
    at BIGINT NOT NULL,
    session BOOLEAN NOT NULL,
    PRIMARY KEY (project, key)
);

CREATE TABLE aerie_limits (
    project TEXT NOT NULL PRIMARY KEY REFERENCES projects (id),
    wakes_a_day BIGINT NOT NULL
);
