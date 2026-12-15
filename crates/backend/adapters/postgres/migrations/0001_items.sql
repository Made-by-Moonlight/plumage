CREATE TABLE items (
    name TEXT PRIMARY KEY NOT NULL,
    title TEXT NOT NULL,
    verifies TEXT,
    tags TEXT NOT NULL,
    added_at BIGINT NOT NULL,
    state TEXT NOT NULL CHECK (state IN ('open', 'claimed', 'done')),
    plume TEXT,
    claimed_at BIGINT,
    renewed_at BIGINT,
    expires_at BIGINT,
    done_at BIGINT,
    revision BIGINT NOT NULL
);
