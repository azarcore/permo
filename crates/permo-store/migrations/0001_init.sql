-- Permo store schema. `events`, `pack_versions` and `pack_files` are
-- append-only (enforced by trigger); `actors` is the only mutable table and
-- the only place personal data lives.

CREATE TABLE sites (
    site_id    TEXT PRIMARY KEY,
    head_seq   BIGINT NOT NULL,
    head_hash  TEXT NOT NULL,
    created_at TIMESTAMPTZ NOT NULL
);

-- `payload` is TEXT holding the canonical encoding, never jsonb: jsonb would
-- reorder keys and reformat numbers, breaking the hash chain.
CREATE TABLE events (
    site_id        TEXT NOT NULL REFERENCES sites,
    seq            BIGINT NOT NULL,
    kind           TEXT NOT NULL,
    schema_version INT NOT NULL,
    recorded_at    TIMESTAMPTZ NOT NULL,
    payload        TEXT NOT NULL,
    prev_hash      TEXT NOT NULL,
    hash           TEXT NOT NULL,
    PRIMARY KEY (site_id, seq)
);

CREATE FUNCTION events_append_only() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
    RAISE EXCEPTION 'events are append-only';
END;
$$;

CREATE TRIGGER events_append_only
    BEFORE UPDATE OR DELETE ON events
    FOR EACH ROW EXECUTE FUNCTION events_append_only();

-- Published packs are immutable (spec §8.2).
CREATE TABLE pack_versions (
    pack_id      TEXT,
    version      TEXT,
    content_hash TEXT NOT NULL,
    published_at TIMESTAMPTZ NOT NULL,
    PRIMARY KEY (pack_id, version)
);

CREATE TABLE pack_files (
    pack_id   TEXT,
    version   TEXT,
    file_name TEXT,
    content   TEXT NOT NULL,
    PRIMARY KEY (pack_id, version, file_name),
    FOREIGN KEY (pack_id, version) REFERENCES pack_versions
);

CREATE TRIGGER pack_versions_append_only
    BEFORE UPDATE OR DELETE ON pack_versions
    FOR EACH ROW EXECUTE FUNCTION events_append_only();

CREATE TRIGGER pack_files_append_only
    BEFORE UPDATE OR DELETE ON pack_files
    FOR EACH ROW EXECUTE FUNCTION events_append_only();

CREATE TABLE actors (
    actor_id     TEXT PRIMARY KEY,
    display_name TEXT,
    contact      TEXT,
    created_at   TIMESTAMPTZ NOT NULL,
    erased_at    TIMESTAMPTZ
);
