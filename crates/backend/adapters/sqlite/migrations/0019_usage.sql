CREATE TABLE item_usage (
    item TEXT NOT NULL,
    plume TEXT NOT NULL,
    session TEXT NOT NULL,
    started_at INTEGER NOT NULL,
    harness TEXT NOT NULL,
    model TEXT,
    input_tokens INTEGER,
    output_tokens INTEGER,
    cache_read_tokens INTEGER,
    cache_write_tokens INTEGER,
    PRIMARY KEY (item, plume, session, started_at)
);

CREATE TABLE model_prices (
    model TEXT PRIMARY KEY NOT NULL,
    input_micros INTEGER NOT NULL,
    output_micros INTEGER NOT NULL,
    cache_read_micros INTEGER,
    cache_write_micros INTEGER,
    set_at INTEGER NOT NULL
);

INSERT INTO model_prices (model, input_micros, output_micros, cache_read_micros, cache_write_micros, set_at)
VALUES
    ('claude-fable-5-2', 8000000, 40000000, 200000, NULL, 1793664000000),
    ('claude-opus-5-5', 4000000, 20000000, 200000, NULL, 1793664000000),
    ('claude-sonnet-5-5', 2000000, 10000000, 100000, NULL, 1793664000000);
