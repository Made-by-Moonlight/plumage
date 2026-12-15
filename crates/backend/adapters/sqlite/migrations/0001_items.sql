CREATE TABLE items (
    name TEXT PRIMARY KEY NOT NULL,
    title TEXT NOT NULL,
    verifies TEXT,
    tags TEXT NOT NULL,
    added_at INTEGER NOT NULL,
    state TEXT NOT NULL CHECK (state IN ('open', 'claimed', 'done')),
    plume TEXT,
    claimed_at INTEGER,
    renewed_at INTEGER,
    expires_at INTEGER,
    done_at INTEGER,
    revision INTEGER NOT NULL
) STRICT;
