CREATE TABLE projects (
    id TEXT PRIMARY KEY NOT NULL,
    title TEXT NOT NULL,
    created_at BIGINT NOT NULL
);

CREATE TABLE chat_work (
    project TEXT NOT NULL REFERENCES projects (id),
    id TEXT NOT NULL,
    position BIGINT NOT NULL,
    label TEXT NOT NULL,
    done BOOLEAN NOT NULL,
    waiting TEXT,
    PRIMARY KEY (project, id)
);

CREATE TABLE chat_messages (
    project TEXT NOT NULL,
    number BIGINT NOT NULL,
    work TEXT NOT NULL,
    by_name TEXT NOT NULL,
    at BIGINT NOT NULL,
    body TEXT NOT NULL,
    PRIMARY KEY (project, number),
    FOREIGN KEY (project, work) REFERENCES chat_work (project, id)
);
