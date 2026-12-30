CREATE TABLE project_suspensions (
    project TEXT NOT NULL REFERENCES projects (id),
    number BIGINT NOT NULL,
    by_name TEXT NOT NULL,
    at BIGINT NOT NULL,
    ends_sessions BOOLEAN NOT NULL,
    ended_by TEXT,
    ended_at BIGINT,
    PRIMARY KEY (project, number)
);

CREATE UNIQUE INDEX project_suspended_now ON project_suspensions (project) WHERE ended_at IS NULL;
