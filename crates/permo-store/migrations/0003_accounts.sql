-- Login accounts and hashed API tokens. Usernames are login handles, not
-- names, and live outside the event log. Plaintext tokens are never stored.
CREATE TABLE accounts (
    account_id    TEXT PRIMARY KEY,
    actor_id      TEXT NOT NULL UNIQUE REFERENCES actors (actor_id),
    username      TEXT NOT NULL UNIQUE,
    password_hash TEXT NOT NULL,
    created_at    TIMESTAMPTZ NOT NULL,
    disabled_at   TIMESTAMPTZ
);

CREATE TABLE api_tokens (
    token_id   TEXT PRIMARY KEY,
    account_id TEXT NOT NULL REFERENCES accounts (account_id),
    token_hash TEXT NOT NULL UNIQUE,
    label      TEXT NOT NULL,
    created_at TIMESTAMPTZ NOT NULL,
    revoked_at TIMESTAMPTZ
);

CREATE INDEX api_tokens_account_idx ON api_tokens (account_id);
