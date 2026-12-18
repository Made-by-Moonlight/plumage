ALTER TABLE threads ADD COLUMN design_agent INTEGER NOT NULL DEFAULT 0;
ALTER TABLE threads ADD COLUMN asked_at INTEGER;
ALTER TABLE threads ADD COLUMN held_by TEXT;
ALTER TABLE threads ADD COLUMN held_since INTEGER;
ALTER TABLE threads ADD COLUMN held_until INTEGER;

ALTER TABLE thread_messages ADD COLUMN designer INTEGER NOT NULL DEFAULT 0;

CREATE TABLE proposals (
    thread TEXT NOT NULL REFERENCES threads (id),
    number INTEGER NOT NULL,
    by_name TEXT NOT NULL,
    at INTEGER NOT NULL,
    decided TEXT,
    why TEXT,
    considered TEXT,
    handled_by TEXT,
    handled_at INTEGER,
    accepted INTEGER,
    PRIMARY KEY (thread, number)
) STRICT;

CREATE TABLE proposed_drafts (
    thread TEXT NOT NULL,
    proposal INTEGER NOT NULL,
    name TEXT NOT NULL,
    position INTEGER NOT NULL,
    title TEXT NOT NULL,
    decision INTEGER NOT NULL,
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
) STRICT;

CREATE TABLE designers (
    plume TEXT PRIMARY KEY NOT NULL,
    repo TEXT NOT NULL,
    seen_at INTEGER NOT NULL
) STRICT;
