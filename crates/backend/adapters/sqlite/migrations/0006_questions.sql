CREATE TABLE questions (
    id TEXT PRIMARY KEY NOT NULL,
    item TEXT NOT NULL REFERENCES items (name),
    plume TEXT NOT NULL,
    asked_at INTEGER NOT NULL,
    question TEXT NOT NULL,
    considered TEXT NOT NULL,
    choices TEXT NOT NULL,
    answer TEXT,
    answered_by TEXT,
    answered_at INTEGER
) STRICT;

CREATE INDEX questions_by_item ON questions (item);
CREATE UNIQUE INDEX one_open_question_per_item ON questions (item) WHERE answer IS NULL;
