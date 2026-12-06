# Permo Multi-Instance Servers (part 1 of the server hardening work): Design

**Status:** approach chosen by the owner on 2026-11-24 ("A, any instance writes").
**Builds on:** `2026-11-22-permo-platform-design.md`: §7.4 (per-site serialised writer plus advisory lock), §7.5 (time and freshness), §15.10 (multiple instances in both deployment modes) and §15.11 (certification readiness). Every rule there still binds.

## 1. Intent

Today a Permo database is served by exactly one server process. `serve` takes a database-wide advisory lock at startup (`Store::acquire_instance_lock`), and a second instance is refused. That was a deliberate stopgap: hazard H7 (clock skew between instances) is marked "avoided for now, deferred".

The platform design promises multiple instances in both the hosted and the self-hosted modes (§15.10). They are needed for availability (one instance can restart while another serves) and for load. This design delivers that.

The server hardening work was a bundle of five items. The owner chose to split it and start with multi-instance. The other four are out of scope here (§3).

**Success:**
- Two or more `permo serve` processes run against one database behind any plain load balancer.
- A user can send each request to a different instance and never notice: writes are accepted anywhere, reads and live streams show every instance's writes within moments, and nothing is lost, duplicated or reordered.
- H7 is closed.

## 2. What already holds

- **No stale write can be recorded today.** `Store::append` takes the expected head and returns `SeqConflict` if another writer appended first. The service then reloads and answers `Conflict`. Two writers on one site therefore cannot record an approval computed from stale state. Multi-instance work is about making instances cooperate smoothly (no `Conflict` errors, fresh reads, live streams that cross instances), not about adding the safety check.
- **The login throttle and signing tickets** already live in PostgreSQL, so they work across instances.
- **The live stream** already replays from the log by `seq` and fills gaps from the log when a live event arrives ahead of the next expected `seq`.

## 3. Goals, non-goals, anti-goals

**Goals**
1. Any instance accepts any request for any site, including writes.
2. Writes to one site are serialised across all instances by a per-site PostgreSQL advisory lock held for the length of the write transaction. Every command is evaluated against the latest recorded state, so a cross-instance write never ends in `Conflict` in normal operation.
3. Every instance learns of every recorded event promptly. Its in-memory site state catches up, and its live streams deliver the event.
4. One clock for recorded time: the database's.
5. The single-instance guard goes away.

**Non-goals (later plans):** the hosted tenant control plane, engine-version replay migration, outbound webhooks, per-principal stream caps, quarantine shared across instances, instance-to-instance forwarding or sticky routing, and shipping a load balancer.

**Anti-goals** (failure even if it "works"):
- Two conflicting approvals recorded because two instances raced.
- A live stream that skips, duplicates or reorders an event.
- A recorded event whose time is earlier than its predecessor's because of a skewed instance clock.
- An instance that waits forever on a lock or on a dead peer.
- A read served from state older than an event the same caller had already seen recorded, after the notification for it arrived.

## 4. Approaches

- **A. Any instance writes (chosen).** Every command takes the site's lock inside its transaction, catches up from the log, then appends. Instances learn of new events through LISTEN/NOTIFY. This is what §7.4 describes ("the lock is the cross-process serialiser; the in-memory writer is the fast path"). It needs no routing, so any load balancer works. Cost: a short catch-up read when a site is written from two instances in turn.
- **B. One owner instance per site.** It needs forwarding between instances or sticky routing, plus ownership handover when an owner dies. It is more machinery for little gain at Permo's write rates. Not chosen.

## 5. Design

### 5.1 The write path

Each instance keeps its per-site actor as the in-process serialiser, the fast path. Every command and every tick the actor runs becomes one database transaction:

1. `BEGIN`.
2. Take the site's transaction-scoped advisory lock: `pg_advisory_xact_lock(<namespace int4>, <site hash int4>)`. The two-int4 form keeps site locks in their own keyspace, apart from the throttle's keys. A hash collision only serialises two sites; it is never unsafe. A `lock_timeout` bounds the wait (§5.6).
3. Read the head `seq`. If it is ahead of the actor's in-memory state, read the missing events, apply them, and queue them for publishing to local live subscribers. This is the catch-up.
4. Read the time from the database (`clock_timestamp()`, truncated to microseconds as today). This is the command's time (§5.3).
5. Evaluate the command against the caught-up state and append, as today, still passing the expected head.
6. `NOTIFY` the events channel with the site id and the new head `seq`, in the same transaction.
7. `COMMIT`, then publish locally and answer the caller.

A tick that changes nothing records nothing and needs no notification. The append keeps its expected-head check as a second line of defence. Under the lock, a `SeqConflict` would mean a bug, and it is still handled fail-closed, as today.

How the store exposes this (one closure-style "locked write" API, or a transaction type passed through the service) is left to the builder. The contract is that steps 2 to 6 happen in one transaction.

### 5.2 Learning about other instances' writes

- Each instance holds one dedicated `LISTEN` connection on the events channel. It is a direct connection, never through a transaction-pooling proxy (§5.6).
- A notification for a site the instance has open sends that site's actor a catch-up request. The actor reads and applies the events after its head and publishes them to its live broadcast. Sites the instance does not have open ignore it.
- **Backstops,** because notifications can be lost when the connection drops:
  - When the listener reconnects, every open site catches up.
  - Every tick checks the head anyway, since it runs under the lock.
  - The live stream's existing gap-fill covers anything still in flight.
- Reads (snapshot, verdict map, check) are served from the in-memory state as today. They are fresh to within the notification latency, typically milliseconds. Read-only `check` stays labelled advisory (§7.4). Only committed transitions are authoritative, and those always run under the lock against caught-up state.

### 5.3 Time (closes H7)

- **Recorded time comes from the database clock,** read inside the locked transaction. Every instance therefore stamps from one clock, and the per-site lock orders the stamps. `TimeWentBackwards` can no longer be caused by skew between instances. It can only come from the database clock itself stepping back, which stays fail-closed.
- The injected `Clock` stays for tests, with a database-clock implementation used by `serve`. How it is wired is left to the builder.
- **Times that are not event times** (token expiry, the 120 s signing-ticket TTL, throttle windows, quarantine windows) keep using each instance's own clock. At startup and every hour, an instance compares its clock with the database's. It logs a warning when they differ by more than 2 s, and refuses to start when they differ by more than 30 s, since then the ticket TTL and throttle windows would mean something different on each instance.
- The hazard log's H7 moves to "mitigated", citing the new requirements (§7).

### 5.4 Ticks and expiry

Every instance's open actors keep ticking on their interval. Because a tick runs under the site lock against caught-up state, two instances ticking the same site record an expiry once. The second tick sees nothing left to change and records nothing.

### 5.5 Supervision and quarantine

These are unchanged and per instance. A site quarantined on one instance may still be served by another; that is accepted. Quarantine protects an instance from a site whose replay panics there, and the log is the shared truth either way.

### 5.6 Operational limits

- `lock_timeout` for the site lock is 4 s, so it fires before the actor's 5 s reply timeout. An expired wait answers `503` (the existing "busy" path), records nothing and is logged.
- The `LISTEN` connection needs a direct connection. With PgBouncer in transaction mode, configure a separate direct URL. A new optional config key, `listen_database_url`, defaults to the main URL. Transaction-scoped advisory locks work through transaction pooling, so writes need no change.
- An instance that loses its database connection stops serving writes (existing errors). On reconnect, its listener catches every open site up.

### 5.7 The single-instance guard (superseded by §11.4)

`acquire_instance_lock`, `INSTANCE_LOCK_KEY` and `StoreError::InstanceLocked` go, along with the startup refusal and its tests. Those tests are replaced by the multi-instance ones (§8).

`sqlx migrate` already serialises concurrent migrations with its own lock, so instances may start together. The builder confirms this with a test that starts two instances at once against an empty database.

## 6. Demo and tooling

- `scripts/demo.sh --instances 2` starts two servers on consecutive ports against one database and prints both URLs.
- `scripts/e2e.sh` gains a two-instance mode used by one new browser test (§8).
- `docs/` gains a short "Running several instances" section: no routing needed, the direct LISTEN connection, the clock check.

## 7. Safety requirements

New requirements go into `docs/safety/requirements.md`, each traced to tests by name:

- **SR-SRV-013:** writes to one site are serialised across instances by a per-site transaction-scoped advisory lock. A command is evaluated against the state including every event recorded by any instance before its lock was granted.
- **SR-SRV-014:** a recorded event's time comes from the database clock, read inside the site's locked transaction.
- **SR-SRV-015:** every instance's live streams deliver events recorded by any instance, gap-free, duplicate-free and in order. A lost notification is recovered by catch-up.
- **SR-SRV-016:** an instance whose clock differs from the database's by more than 30 s refuses to start; above 2 s it warns.

H7 moves to "mitigated" in `docs/safety/hazard-log.md`.

## 8. Testing

Database tests run two in-process servers, each with its own pool, registry and listener, against one test database. Tests:

- **Conflicting approvals across instances:** two conflicting permits are approved at the same moment, one through each instance. Exactly one is approved, and the other is refused by the engine, never by `Conflict`.
- **Live stream across instances:** a stream on instance B delivers an event written through instance A, with no gap and no duplicate.
- **Reads across instances:** a snapshot on B reflects A's write after the notification arrives.
- **Time from the database:** a server with a deliberately skewed injected clock still stamps database time.
- **Double tick:** both instances tick a site with a due expiry, and exactly one expiry is recorded.
- **Listener reconnect:** after the listener's connection is killed, both live streams and reads still catch up.
- **Lock timeout:** a held lock leads to `503` within the timeout, with nothing recorded.
- **Concurrent first start:** two instances start together against an empty database and both migrate safely.
- **Clock check:** skew of 2 s warns, and skew of 30 s refuses to start.

There is also one browser test in two-instance mode: a permit is requested through instance A while the map open on instance B updates live.

## 9. Left to the builder

- The exact store and service API shape for the locked write (§5.1).
- The site-hash function and the namespace constant.
- The NOTIFY payload format (site id and `seq`; it must stay under PostgreSQL's 8000-byte limit).
- How the catch-up request reaches an actor.
- The wiring of the database clock.
- The listener's reconnect back-off.
- The test harness layout.

## 11. Rules settled after design review

1. **Pre-checks run under the lock.**
   - Every check `SiteService::execute` makes before it evaluates runs inside the locked transaction, after catch-up, on the transaction's own connection. That covers `require_actors`, `require_live_admin_left` and the pack lookup for `ActivatePacks`.
   - Two `RevokeRole` commands on one site are therefore serialised, so `LastLiveAdmin` holds across instances.
   - Erasing or disabling an account is not a site write and takes no site lock. Its race with a site write is the same residual as in the server core ("erase_actor races LastLiveAdmin check"). It is not new, and it stays out of scope.
   - No pool read happens while the transaction holds its connection (no deadlock on a small pool).
2. **Your own writes never seem to vanish.** This is the reasonable-person reading of "never notice".
   - Every write response already carries the new `seq`.
   - Reads accept an optional minimum seq, sent as the request header `Permo-Min-Seq` so that one place in the client covers every read (decided while planning). When the instance's state is behind it, the actor catches up from the log at once, before answering. There is no waiting on a notification.
   - The web client sends the highest `seq` it has seen.
   - Test: write on A, read at once on B with `min_seq`, and the write is there.
3. **One database time per command.**
   - The actor no longer stamps `CommandEnvelope.now` up front. The time is read from the database after the lock is granted, and that one value feeds both `env.now` (what the engine evaluates against) and `recorded_at`.
   - `FutureTime`, which applies to caller-supplied times such as the CLI's recorded scenarios, is checked against that database time.
   - Existing tests of the time rules are kept, with their clock source updated.
4. **First rollout is a cutover; versions are never mixed.**
   - The database-wide guard is not removed. It turns into a shared/exclusive pair:
     - new instances hold the instance key in **shared** mode (`pg_try_advisory_lock_shared`), so they coexist;
     - an old single-instance binary asks for it **exclusive** and is refused while any new instance runs;
     - a new instance is refused while an old one runs.
   - Each instance also records its build's engine version in a small `instances` table, refreshed every 10 s. A starting instance refuses to run if a live peer (seen within 30 s) has a different engine version.
   - Upgrades are "stop all, then start" until the engine-version replay plan. This replaces §5.7's "removed entirely".
5. **Writes get their own connection pool.**
   - Writes hold a connection while they wait on a site lock, so they use a separate writer pool: `writer_max_connections`, default 8.
   - Auth, the throttle, tickets and reads keep the main pool, so a busy site cannot starve sign-in.
   - The `LISTEN` connection is a third, single connection.
6. **Sites created elsewhere open on demand.**
   - A site created through A and requested through B opens from the database on first use. The registry must not cache "unknown site"; it already drops the slot, and the builder adds a cross-instance test.
   - Site creation needs no notification.
7. **A lock timeout spends the signing ticket.** The ticket is consumed before the write, so a `503` after a lock timeout means signing again. That is accepted: it is rare and fails safe.

## 10. Calls made in this design (check these)

1. **Recorded time from the database clock.** The alternative was each instance's clock plus a skew check. This makes every stamp consistent by construction.
2. **The clock check thresholds:** warn at 2 s, refuse at 30 s.
3. **`lock_timeout` is 4 s,** below the 5 s actor reply timeout.
4. **Quarantine stays per instance.**
5. **Reads stay in memory,** fresh to within the notification latency. They do not take the lock.
6. **The single-instance guard becomes a shared/exclusive pair, with an engine-version check** (§11.4).
