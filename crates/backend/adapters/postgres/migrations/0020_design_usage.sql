CREATE TABLE design_usage (
    thread TEXT NOT NULL,
    plume TEXT NOT NULL,
    session TEXT NOT NULL,
    started_at BIGINT NOT NULL,
    harness TEXT NOT NULL,
    model TEXT,
    input_tokens BIGINT,
    output_tokens BIGINT,
    cache_read_tokens BIGINT,
    cache_write_tokens BIGINT,
    PRIMARY KEY (thread, plume, session, started_at)
);
