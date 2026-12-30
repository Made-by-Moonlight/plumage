CREATE TABLE idea_sources (
    project TEXT PRIMARY KEY REFERENCES projects (id),
    owner TEXT NOT NULL,
    repo TEXT NOT NULL,
    people TEXT NOT NULL,
    connected_at BIGINT NOT NULL,
    tag TEXT
);

CREATE TABLE ideas (
    project TEXT NOT NULL REFERENCES projects (id),
    number BIGINT NOT NULL,
    level TEXT NOT NULL,
    level_at BIGINT NOT NULL,
    vouched_title TEXT,
    vouched_body TEXT,
    held BOOLEAN NOT NULL,
    sent BOOLEAN NOT NULL,
    work TEXT,
    told TEXT NOT NULL,
    blocked_by TEXT NOT NULL,
    PRIMARY KEY (project, number)
);
