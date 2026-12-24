CREATE TABLE chat_decisions (
    project TEXT NOT NULL,
    work TEXT NOT NULL,
    number BIGINT NOT NULL,
    by_name TEXT NOT NULL,
    at BIGINT NOT NULL,
    decided TEXT NOT NULL,
    why TEXT NOT NULL,
    considered TEXT NOT NULL,
    PRIMARY KEY (project, work, number),
    FOREIGN KEY (project, work) REFERENCES chat_work (project, id)
);

CREATE TABLE chat_proposals (
    project TEXT NOT NULL,
    work TEXT NOT NULL,
    number BIGINT NOT NULL,
    by_name TEXT NOT NULL,
    at BIGINT NOT NULL,
    decided TEXT,
    why TEXT,
    considered TEXT,
    handled_by TEXT,
    handled_at BIGINT,
    accepted BOOLEAN,
    PRIMARY KEY (project, work, number),
    FOREIGN KEY (project, work) REFERENCES chat_work (project, id)
);

CREATE TABLE chat_drafts (
    project TEXT NOT NULL,
    work TEXT NOT NULL,
    proposal BIGINT NOT NULL,
    name TEXT NOT NULL,
    position BIGINT NOT NULL,
    title TEXT NOT NULL,
    decision BIGINT NOT NULL,
    tags TEXT NOT NULL,
    outcome TEXT NOT NULL,
    why TEXT,
    repo TEXT,
    checks TEXT NOT NULL,
    paths TEXT NOT NULL,
    out_of_scope TEXT NOT NULL,
    needs TEXT NOT NULL,
    reads TEXT NOT NULL,
    issues TEXT NOT NULL,
    priority BOOLEAN NOT NULL,
    sent_by TEXT,
    sent_at BIGINT,
    sent_position BIGINT,
    PRIMARY KEY (project, work, proposal, name),
    FOREIGN KEY (project, work, proposal) REFERENCES chat_proposals (project, work, number)
);
