ALTER TABLE items ADD COLUMN decided_in TEXT;

CREATE TABLE threads (
    id TEXT PRIMARY KEY NOT NULL,
    title TEXT NOT NULL,
    tags TEXT NOT NULL,
    repo TEXT,
    started_by TEXT NOT NULL,
    started_at INTEGER NOT NULL,
    closed_by TEXT,
    closed_at INTEGER,
    revision INTEGER NOT NULL
) STRICT;

CREATE TABLE thread_messages (
    thread TEXT NOT NULL REFERENCES threads (id),
    number INTEGER NOT NULL,
    by_name TEXT NOT NULL,
    at INTEGER NOT NULL,
    body TEXT NOT NULL,
    PRIMARY KEY (thread, number)
) STRICT;

CREATE TABLE decisions (
    thread TEXT NOT NULL REFERENCES threads (id),
    number INTEGER NOT NULL,
    answers TEXT,
    PRIMARY KEY (thread, number)
) STRICT;

CREATE TABLE decision_wordings (
    thread TEXT NOT NULL,
    decision INTEGER NOT NULL,
    number INTEGER NOT NULL,
    by_name TEXT NOT NULL,
    at INTEGER NOT NULL,
    decided TEXT NOT NULL,
    why TEXT NOT NULL,
    considered TEXT NOT NULL,
    PRIMARY KEY (thread, decision, number),
    FOREIGN KEY (thread, decision) REFERENCES decisions (thread, number)
) STRICT;

CREATE TABLE thread_drafts (
    thread TEXT NOT NULL REFERENCES threads (id),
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
    sent_by TEXT,
    sent_at INTEGER,
    PRIMARY KEY (thread, name)
) STRICT;
