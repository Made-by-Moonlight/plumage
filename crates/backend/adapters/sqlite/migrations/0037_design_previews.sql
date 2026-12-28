CREATE TABLE design_previews (
    project TEXT NOT NULL REFERENCES projects (id),
    name TEXT NOT NULL,
    version INTEGER NOT NULL,
    picture BLOB,
    reason TEXT,
    link TEXT,
    PRIMARY KEY (project, name, version),
    CHECK ((picture IS NOT NULL) <> (reason IS NOT NULL AND link IS NOT NULL))
) STRICT;
