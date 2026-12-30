CREATE TABLE work_waits (
    project TEXT NOT NULL,
    work TEXT NOT NULL,
    needs_project TEXT NOT NULL,
    needs_work TEXT NOT NULL,
    PRIMARY KEY (project, work, needs_project, needs_work)
);
