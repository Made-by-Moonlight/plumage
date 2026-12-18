ALTER TABLE threads ADD COLUMN design_agent BOOLEAN NOT NULL DEFAULT FALSE;
ALTER TABLE threads ADD COLUMN asked_at BIGINT;
ALTER TABLE threads ADD COLUMN held_by TEXT;
ALTER TABLE threads ADD COLUMN held_since BIGINT;
ALTER TABLE threads ADD COLUMN held_until BIGINT;

ALTER TABLE thread_messages ADD COLUMN designer BOOLEAN NOT NULL DEFAULT FALSE;

CREATE TABLE proposals (
    thread TEXT NOT NULL REFERENCES threads (id),
    number BIGINT NOT NULL,
    by_name TEXT NOT NULL,
    at BIGINT NOT NULL,
    decided TEXT,
    why TEXT,
    considered TEXT,
    handled_by TEXT,
    handled_at BIGINT,
    accepted BOOLEAN,
    PRIMARY KEY (thread, number)
);

CREATE TABLE proposed_drafts (
    thread TEXT NOT NULL,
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
    PRIMARY KEY (thread, proposal, name),
    FOREIGN KEY (thread, proposal) REFERENCES proposals (thread, number)
);

CREATE TABLE designers (
    plume TEXT PRIMARY KEY NOT NULL,
    repo TEXT NOT NULL,
    seen_at BIGINT NOT NULL
);
