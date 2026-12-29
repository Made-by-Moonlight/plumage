CREATE TABLE spec_wordings (
    work TEXT NOT NULL,
    line BIGINT NOT NULL,
    position BIGINT NOT NULL,
    by_name TEXT NOT NULL,
    at BIGINT NOT NULL,
    text TEXT NOT NULL,
    cause_kind TEXT NOT NULL,
    cause_name TEXT NOT NULL,
    PRIMARY KEY (work, line, position)
);
