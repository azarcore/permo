-- Single-use re-authentication tickets for signed actions. Only the SHA-256
-- hex of a ticket is stored; a ticket is bound to one actor, lives 120 s and
-- is consumed atomically (`used_at`).
CREATE TABLE signing_tickets (
    ticket_id   TEXT PRIMARY KEY,
    ticket_hash TEXT NOT NULL UNIQUE,
    actor_id    TEXT NOT NULL,
    issued_at   TIMESTAMPTZ NOT NULL,
    expires_at  TIMESTAMPTZ NOT NULL,
    used_at     TIMESTAMPTZ
);
