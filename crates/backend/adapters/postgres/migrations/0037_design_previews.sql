CREATE TABLE design_previews (
    project TEXT NOT NULL REFERENCES projects (id),
    name TEXT NOT NULL,
    version BIGINT NOT NULL,
    picture BYTEA,
    reason TEXT,
    link TEXT,
    PRIMARY KEY (project, name, version),
    CHECK ((picture IS NOT NULL) <> (reason IS NOT NULL AND link IS NOT NULL))
);
