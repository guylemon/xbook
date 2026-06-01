CREATE TABLE users (
    id TEXT PRIMARY KEY,
    username TEXT,
    name TEXT,
    profile_image_url TEXT,
    fetched_at TEXT
);

CREATE TABLE bookmarks (
    tweet_id TEXT PRIMARY KEY,
    text TEXT NOT NULL,
    author_id TEXT NOT NULL REFERENCES users(id),
    created_at TEXT,
    lang TEXT,
    public_metrics TEXT,
    referenced_tweets TEXT,
    entities TEXT,
    raw_json TEXT
);

CREATE TABLE sync_state (
    key TEXT PRIMARY KEY,
    value TEXT
);
