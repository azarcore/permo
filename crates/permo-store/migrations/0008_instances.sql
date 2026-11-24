-- Server instances sharing this database: one row per running instance,
-- refreshed by a heartbeat. Used to refuse mixed engine versions.
CREATE TABLE instances (
    instance       TEXT PRIMARY KEY,
    engine_version TEXT NOT NULL,
    started_at     TIMESTAMPTZ NOT NULL,
    last_seen      TIMESTAMPTZ NOT NULL
);
