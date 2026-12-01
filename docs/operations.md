# Running Permo

Notes for whoever runs `permo serve`. Design and rules:
`docs/design/2026-11-24-permo-multi-instance-design.md`. Safety
requirements: SR-SRV-013 to SR-SRV-017 in `docs/safety/requirements.md`.

## Running several instances

Any number of `permo serve` processes can serve one database. Each one
accepts writes, and each shows the events the others record.

- **Start them the same way.** Same `database_url`, same build, a different
  `bind` address each. Nothing more is needed: no leader, no coordination
  service.
- **No routing is needed.** Put any load balancer, or none, in front. A
  client can be sent to a different instance on every request: the web app
  sends the highest event `seq` it has seen as `Permo-Min-Seq` on its reads,
  and an instance that is behind catches up from the log before it answers,
  so a person never fails to see their own write. A live stream can resume
  (`from=<seq>`) on any instance.
- **One lock per site orders the writes.** Every command takes the site's
  database advisory lock, catches up on what other instances recorded, then
  decides. Two conflicting approvals sent to two instances at once: one
  wins, the other is refused as it would be on one server (SR-SRV-013).
- **Time comes from the database.** Events are stamped with the database
  clock inside the locked transaction (SR-SRV-014), so clocks of the
  instances never reach the log.
- **Try it:** `scripts/demo.sh --instances 2` starts two instances of the
  demo on consecutive ports and prints both URLs. Sign in to both and watch
  one follow the other.

### How instances hear of each other's writes

Each instance keeps one dedicated connection that does `LISTEN` on the
database. A write sends a notification in its own transaction, and the other
instances catch the site up at once. If the connection drops the instance
reconnects and catches every open site up, so a lost notification is never
lost for good (SR-SRV-015).

That connection must be a **direct** PostgreSQL connection. `LISTEN` does not
work through a pooler in transaction mode (PgBouncer's default), and neither
do the two other things that need a session: the **instance lock** (a
session-level shared advisory lock, held for as long as the instance runs) and
the **migrations** (sqlx takes a session-level advisory lock). So
`listen_database_url` (file key; environment `PERMO_LISTEN_DATABASE_URL`) is
"the direct URL": the listener, the instance lock and the migrations all use
it. Unset, they use `database_url`. If `database_url` goes through a
transaction-mode pooler, set `listen_database_url` to a direct URL of the same
database. Everything else works through transaction pooling: site writes and
the sign-in throttle take transaction-scoped advisory locks only.

An instance checks its lock connection every 10 s. If the session was lost it
takes the shared lock again. If an old single-instance server holds the key
exclusively by then, or the lock cannot be confirmed at all (the database is
unreachable or silent: each check and re-take is bounded to 5 s), the instance
logs an error and **refuses writes** (`503 fenced`) until a later check takes
the lock again; reads still work. Between losing the session and the next
check (up to 10 s) the instance still accepts writes: the per-site locks keep
those writes correct, only the exclusion of an old single-instance server is
late.

### Connections

Writes wait on the site lock while holding a connection, so they use a pool of
their own, apart from reads, sign-in and the throttle. `writer_max_connections`
(environment `PERMO_WRITER_MAX_CONNECTIONS`, default 8) sizes it: it caps how
many writes one instance can have in flight at once. A server uses that
pool, a main pool of 10 connections (fixed), one listener connection and one
that holds the instance lock (both direct, see above), so plan for `writer_max_connections + 12` database
connections per instance, and
keep the sum over all instances below PostgreSQL's `max_connections`.

### The clock check

At startup, and every hour, an instance compares its clock with the
database's. Event times do not depend on it, but token expiry, the 120 s
signing-ticket lifetime and the sign-in throttle do.

| Difference | Result |
|------------|--------|
| up to 2 s | nothing |
| more than 2 s | a warning in the log |
| more than 30 s | the instance refuses to start (the hourly check only warns) |

Run NTP (or the platform's time sync) on every host. A refusal at startup
names the difference; fix the host's clock and start again (SR-SRV-016).

### `503 busy` and `503 timeout`

A write that cannot get the site's lock within 4 s answers `503 busy` with
`Retry-After: 1`. **Nothing was recorded**, so it is safe to retry at once. A
signed command's signing ticket is spent by then: sign again.

A command that waits in the queue behind such a write can run past the 5 s
reply window and answer `503 timeout`. That means the **outcome is unknown**:
the command may still run when its turn comes. Read the site's events (or the
permit) before retrying after `timeout`. `503 outcome_unknown` means the same.

### When an instance or the database misbehaves

- **A frozen or partitioned instance** cannot hold a site for good. A write's
  transaction is ended by the database after 10 s idle (and no statement may
  run longer than 10 s), which releases the site lock; the instance's actor
  gives up on a write after 12 s (`503 outcome_unknown`, then the site is
  reopened from the log). Until then other instances answer `503 busy`.
- **Saturated writers.** A write that cannot get a writer connection within
  2 s answers `503 busy` too.
- **The database clock steps back** (for instance a failover to a server with
  a slower clock): event times may not go backwards, so writes are refused
  with `time_went_backwards` until the clock has caught up. Nothing is
  recorded meanwhile; reads are unaffected.
- **Heartbeats fail for more than 30 s** (logged at error level: "heartbeats
  keep failing"): the other instances now treat this one as gone, so a new
  instance of another engine version could start next to it. Fix the
  connection or stop the instance.

### Upgrades: stop all, then start

Instances of different engine versions must never run together. Each instance
records its version in a heartbeat row (refreshed every 10 s, removed on a
graceful stop). An instance that starts while a peer with another version has
been seen in the last 30 s **refuses to start** and names the peer
(SR-SRV-017).

So an upgrade is: stop every instance, wait for them to stop (a killed
instance's row expires after 30 s), start the new build. No rolling upgrades
yet.

### Old single-instance servers

A server from before multi-instance support holds the database's instance
lock exclusively. It and the new instances exclude each other, in both
directions: a new instance is refused while an old server runs, and an old
server is refused while any new instance runs. Move to the new build by
stopping the old server first, as for any upgrade.

### What an instance does when the database is away

It stops serving writes and answers with the usual errors. When the database
is back, its listener reconnects and every open site catches up. A site that
fails its checks on one instance (quarantine) can still be served by another;
the event log is the shared truth.

### Release builds

The test seams (`test-seams` in `permo-server`, `test-faults` in
`permo-store`) refuse to compile without debug assertions, so a release build
can never contain them. Build releases with `cargo build --release -p
permo-cli`; `cargo test --release` is not supported.
