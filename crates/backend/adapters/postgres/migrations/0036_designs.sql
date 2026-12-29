CREATE TABLE chat_designs (
    project TEXT NOT NULL REFERENCES projects (id),
    name TEXT NOT NULL,
    version BIGINT NOT NULL,
    by_name TEXT NOT NULL,
    at BIGINT NOT NULL,
    html TEXT NOT NULL,
    PRIMARY KEY (project, name, version)
);
