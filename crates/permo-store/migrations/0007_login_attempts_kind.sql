-- Re-authentication (signing-ticket) attempts are throttled apart from
-- anonymous logins (ruling S19): `kind` 'login' rows count per username and
-- per client IP bucket; 'reauth' rows count per account username only, so
-- anonymous failures can never block a signed-in person's re-authentication
-- and re-authentication failures never lock the username's login.
ALTER TABLE login_attempts
    ADD COLUMN kind TEXT NOT NULL DEFAULT 'login'
        CHECK (kind IN ('login', 'reauth'));
ALTER TABLE login_attempts ALTER COLUMN kind DROP DEFAULT;
CREATE INDEX login_attempts_kind_username_idx ON login_attempts (kind, username, attempted_at);
COMMENT ON COLUMN login_attempts.ip IS
    'The client IP bucket of the attempt (IPv4 address, IPv6 /64 as "<prefix>::/64", or "unknown"), not the raw peer address.';
COMMENT ON COLUMN login_attempts.success IS
    'false while pending or failed; set to true once by a successful attempt.';
