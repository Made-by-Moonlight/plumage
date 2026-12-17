CREATE TABLE questions (
    id TEXT PRIMARY KEY NOT NULL,
    item TEXT NOT NULL REFERENCES items (name),
    settled_at INTEGER
) STRICT;

CREATE INDEX questions_by_item ON questions (item);
CREATE UNIQUE INDEX one_open_question_per_item ON questions (item) WHERE settled_at IS NULL;

CREATE TABLE question_turns (
    question TEXT NOT NULL REFERENCES questions (id),
    number INTEGER NOT NULL,
    kind TEXT NOT NULL,
    by_name TEXT NOT NULL,
    at INTEGER NOT NULL,
    body TEXT,
    why_it_matters TEXT,
    facts TEXT,
    choices TEXT NOT NULL,
    leads_to TEXT NOT NULL,
    PRIMARY KEY (question, number)
) STRICT;
