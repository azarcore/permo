-- The erasable texts of training records (competency design §5.2): the
-- certificate reference and the withdrawal reason often identify a person,
-- so they live here, never in the event log. The log carries only
-- sha256(salt || text) of each; the random per-text salt is kept with the
-- text, so erasing the record's subject (which nulls texts and salts) leaves
-- a logged hash that can no longer be checked against a guessed text.
-- Record ids (`TR-<n>`) are per site. Rows are written in the same
-- transaction as the event they belong to.
CREATE TABLE training_texts (
    site_id           TEXT NOT NULL,
    record_id         TEXT NOT NULL,
    -- The record's subject (the trainee), whose erasure blanks the row.
    actor_id          TEXT NOT NULL,
    certificate       TEXT,
    certificate_salt  TEXT,
    withdrawal_reason TEXT,
    reason_salt       TEXT,
    PRIMARY KEY (site_id, record_id)
);

CREATE INDEX training_texts_actor ON training_texts (actor_id);
