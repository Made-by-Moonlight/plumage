CREATE TABLE spec_wordings (
    project TEXT NOT NULL,
    work TEXT NOT NULL,
    line BIGINT NOT NULL,
    position BIGINT NOT NULL,
    by_name TEXT NOT NULL,
    at BIGINT NOT NULL,
    text TEXT NOT NULL,
    cause_kind TEXT NOT NULL,
    cause_name TEXT NOT NULL,
    PRIMARY KEY (project, work, line, position)
);

CREATE TABLE spec_built_differently (
    project TEXT NOT NULL,
    work TEXT NOT NULL,
    line BIGINT NOT NULL,
    item TEXT NOT NULL,
    by_name TEXT NOT NULL,
    at BIGINT NOT NULL,
    how TEXT NOT NULL,
    settled_kind TEXT NOT NULL,
    settled_name TEXT NOT NULL,
    PRIMARY KEY (project, work, line, item)
);
