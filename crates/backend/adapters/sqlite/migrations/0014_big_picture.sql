ALTER TABLE threads ADD COLUMN kind TEXT NOT NULL DEFAULT 'feature';
ALTER TABLE threads ADD COLUMN follows TEXT NOT NULL DEFAULT '';

CREATE TABLE proposed_threads (
    thread TEXT NOT NULL,
    proposal INTEGER NOT NULL,
    position INTEGER NOT NULL,
    title TEXT NOT NULL,
    about TEXT NOT NULL,
    follows TEXT NOT NULL,
    PRIMARY KEY (thread, proposal, position),
    FOREIGN KEY (thread, proposal) REFERENCES proposals (thread, number)
) STRICT;
