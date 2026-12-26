CREATE TABLE chat_images (
    project TEXT NOT NULL,
    number BIGINT NOT NULL,
    position BIGINT NOT NULL,
    name TEXT NOT NULL,
    media_type TEXT NOT NULL,
    data BYTEA NOT NULL,
    PRIMARY KEY (project, number, position),
    FOREIGN KEY (project, number) REFERENCES chat_messages (project, number) ON DELETE CASCADE
);
