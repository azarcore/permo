-- Advisory verdict-map requests. Not part of the hash-chained event log: the
-- map itself is not recorded decision by decision; only that it was viewed.
CREATE TABLE view_log (
    id           BIGSERIAL PRIMARY KEY,
    site_id      TEXT NOT NULL REFERENCES sites (site_id),
    actor_id     TEXT NOT NULL,
    work_type    TEXT NOT NULL,
    window_start TIMESTAMPTZ NOT NULL,
    window_end   TIMESTAMPTZ,
    requested_at TIMESTAMPTZ NOT NULL
);

CREATE INDEX view_log_site_idx ON view_log (site_id, id);
