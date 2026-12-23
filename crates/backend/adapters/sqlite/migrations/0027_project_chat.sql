CREATE TABLE projects (
    id TEXT PRIMARY KEY NOT NULL,
    title TEXT NOT NULL,
    created_at INTEGER NOT NULL
) STRICT;

CREATE TABLE chat_work (
    project TEXT NOT NULL REFERENCES projects (id),
    id TEXT NOT NULL,
    position INTEGER NOT NULL,
    label TEXT NOT NULL,
    done INTEGER NOT NULL,
    waiting TEXT,
    PRIMARY KEY (project, id)
) STRICT;

CREATE TABLE chat_messages (
    project TEXT NOT NULL,
    number INTEGER NOT NULL,
    work TEXT NOT NULL,
    by_name TEXT NOT NULL,
    at INTEGER NOT NULL,
    body TEXT NOT NULL,
    PRIMARY KEY (project, number),
    FOREIGN KEY (project, work) REFERENCES chat_work (project, id)
) STRICT;

INSERT INTO projects (id, title, created_at)
SELECT id, title, started_at FROM threads;

INSERT INTO chat_work (project, id, position, label, done, waiting)
SELECT id, id, 1, title, closed_at IS NOT NULL, NULL FROM threads;

INSERT INTO chat_messages (project, number, work, by_name, at, body)
SELECT thread, number, thread, by_name, at, body FROM thread_messages;
