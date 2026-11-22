-- Login and re-authentication attempts, for throttling (5 failures within
-- 15 minutes per username or per client IP). `ip` is the connection's peer
-- address (no proxy headers are trusted). Rows are never updated.
CREATE TABLE login_attempts (
    id           BIGSERIAL PRIMARY KEY,
    username     TEXT NOT NULL,
    ip           TEXT NOT NULL,
    attempted_at TIMESTAMPTZ NOT NULL,
    success      BOOLEAN NOT NULL
);
CREATE INDEX login_attempts_username_idx ON login_attempts (username, attempted_at);
CREATE INDEX login_attempts_ip_idx ON login_attempts (ip, attempted_at);
