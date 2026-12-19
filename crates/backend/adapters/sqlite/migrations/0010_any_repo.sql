ALTER TABLE items ADD COLUMN reads TEXT NOT NULL DEFAULT '';
ALTER TABLE thread_drafts ADD COLUMN reads TEXT NOT NULL DEFAULT '';
ALTER TABLE proposed_drafts ADD COLUMN reads TEXT NOT NULL DEFAULT '';

CREATE TABLE designers_in_repos (
    plume TEXT NOT NULL,
    repo TEXT NOT NULL,
    seen_at INTEGER NOT NULL,
    PRIMARY KEY (plume, repo)
) STRICT;
INSERT INTO designers_in_repos (plume, repo, seen_at) SELECT plume, repo, seen_at FROM designers;
DROP TABLE designers;
ALTER TABLE designers_in_repos RENAME TO designers;

CREATE TABLE work_asked (
    repo TEXT PRIMARY KEY NOT NULL,
    asked_at INTEGER NOT NULL
) STRICT;
