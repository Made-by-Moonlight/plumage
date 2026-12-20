CREATE TABLE design_usage (
    thread TEXT NOT NULL,
    plume TEXT NOT NULL,
    session TEXT NOT NULL,
    started_at INTEGER NOT NULL,
    harness TEXT NOT NULL,
    model TEXT,
    input_tokens INTEGER,
    output_tokens INTEGER,
    cache_read_tokens INTEGER,
    cache_write_tokens INTEGER,
    PRIMARY KEY (thread, plume, session, started_at)
);
