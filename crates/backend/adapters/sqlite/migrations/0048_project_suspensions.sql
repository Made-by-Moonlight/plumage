CREATE TABLE project_suspensions (
    project TEXT NOT NULL REFERENCES projects (id),
    number INTEGER NOT NULL,
    by_name TEXT NOT NULL,
    at INTEGER NOT NULL,
    ends_sessions INTEGER NOT NULL,
    ended_by TEXT,
    ended_at INTEGER,
    PRIMARY KEY (project, number)
) STRICT;

CREATE UNIQUE INDEX project_suspended_now ON project_suspensions (project) WHERE ended_at IS NULL;
