# Running Permo

Notes for whoever runs `permo serve`. Design and rules:
`docs/design/2026-11-24-permo-multi-instance-design.md`. Safety
requirements: SR-SRV-013 to SR-SRV-017, SR-ENG-011 to SR-ENG-013 in `docs/safety/requirements.md`.
Isolations (lockout/tagout), gas tests and training are at the end:
[Isolations](#isolations), [Gas tests](#gas-tests), [Training](#training).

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

### Upgrades

Each instance records its engine version in a heartbeat row (refreshed every
10 s, removed on a graceful stop). A site is upgraded to a newer engine the
first time a new instance opens it: the instance records an `EngineUpgraded`
event, which re-checks every live permit under the new engine (a permit the new
engine judges unsafe is suspended) and records the result in the log. This
happens at startup, before the instance serves the site, and only on an
instance that is not fenced. A site that is not opened stays on its old engine.
Until the upgrade is recorded the site refuses every command.

**An instance refuses to start** while a peer seen in the last 30 s runs an
engine it does not know, or one older than 0.3.0, and names the peer
(SR-SRV-017). Versions from 0.3.0 on can run together.

**From 0.2.0 to 0.3.0 (stop all, then start).** 0.2.0 cannot read
`engine_upgraded` and cannot drain, so it must never run beside a newer
build. Stop every instance, wait for them to stop (a killed instance's row
expires after 30 s), then start the new build. The first start upgrades each
site; the old 0.2.0 events are replayed and re-proved under the new engine.

**From 0.3.0 on (rolling).**

1. Start the new instances. Each upgrades the sites it opens.
2. Watch the old instances' `GET /api/ready` (no authentication needed). It
   answers `200 {"ready": true}` while the instance serves every site, and
   `503 {"ready": false, "reason": "draining"}` once any site has been
   upgraded past it. Take a draining instance out of the load balancer.
3. Stop the old instances.

A site upgraded past an old instance answers `503 upgraded` there, for reads,
writes and streams: the old instance never writes to it and the site is not
quarantined. Clients retry (the web UI shows the site unavailable and retries);
the new instances serve it. Until the old instance is stopped it can still show
reads from its pre-upgrade state, and an instance that is fenced, or that has
opened a site but not yet upgraded it, serves reads from the old engine's
state while it refuses writes; route reads to the new instances.

An instance that finds a log it does not know how to read (a corrupt version,
an older or unrecognised one) does not drain: it fails loudly instead.

**There is no downgrade.** After the first upgrade of a site, an older build
cannot be run against that database again: it opens the upgraded sites as
drained (`503 upgraded`) and its `GET /api/ready` answers `503 draining`
permanently. Rolling back means restoring the database from a backup taken
before the upgrade; plan the upgrade on that basis.

**Spotting a site that has not upgraded.** An instance whose upgrade of a site
fails logs, at error level, `upgrade failed` with the site and the error. The
site then stays on its old engine, refuses every command, and the instance
retries the upgrade the next time the site's actor runs. To check a site from
outside, run `permo events verify --site S`: the last `segment engine V ...`
line names the engine of the log's final segment, which is the running
engine's version once the site has been upgraded (the `EngineUpgraded` event
is the start of that segment). A site whose last segment still names an older
engine has not been upgraded. Never ignore an `upgrade failed` line: fix its
cause (a missing pack, a database error, a fenced instance) and restart or
wait for the retry.

**Never serve with a test engine variant.** A debug build with a test engine
variant (version ending in `-test`) refuses `permo serve` at once: it would
record an upgrade to an engine no release knows.

**Effects guard objections.** A command that records `effects` is checked
live: the effects alone must rebuild the state the command produced.
Commands that increase risk are refused when the check fails. Commands that
reduce risk (suspend, reject, cancel, complete, close, close area, revoke
role, ticks) are never refused: they are recorded, and the server logs at
error level `effects guard objected to a risk-reducing command; recorded
anyway` with the site and the event's sequence number. Report such a line:
a future engine that replays that site from its recorded effects may refuse
to open it until the log is repaired (H21 residual 8 in
`docs/safety/hazard-log.md`).

Always run `scripts/check.sh` in CI, not a bare `cargo test`: the rolling-peer
tests need the engine-variant builds that the script runs.

### Verifying a site's log

`permo events verify --site S [--recheck]` (with the store's database URL as for
the other `events` commands) verifies the hash chain, then replays the log as
a server open would, read-only. It never records anything. Lines:

| Line | Meaning |
|------|---------|
| `ok: N events, head SEQ HASH` | The hash chain is sound. Always printed first, even when the next steps cannot run. |
| `prefix to seq N: chain only` | Events up to N lie before the checkpoint the replay starts from, and are checked by the hash chain only. |
| `segment engine V seq A..B: re-executed` | That stretch was written by an engine that the running engine replays exactly; every event was re-executed and compared. |
| `segment engine V seq A..B: applied as recorded` | A breaking older engine: its recorded `effects` were applied after consistency checks, not re-proved. |
| `segment ... : chain only` | Checked by the hash chain only. |
| `segments: not checked (reason)` | This build cannot plan or resolve the log (an engine newer than this build, a pack source that is missing). The chain verdict above still stands; the command succeeds. A log naming a corrupt, unparseable or older-than-history engine is not this case: it is a failure (exit 1), as the server refuses to open such a site. |

The command fails (exit 1) on a broken chain, or on a divergence, rejection or
inconsistency in a re-executed or recorded segment; the error says that the
chain itself verified when it did.

`--recheck` additionally re-executes every older segment under the running
engine and lists the events it would decide differently:

| Line | Meaning |
|------|---------|
| `recheck under engine V: no older event decides differently` | The running engine agrees with every older decision. |
| `recheck under engine V: N older event(s) would decide differently` | Followed by one `seq N kind` line per such event with the changed fields (for example `decision.verdict green -> red`) and one `effects differ (N fields)` line. |
| `recheck note: ...` | A note on events the recheck skipped or could not compare. |
| `recheck: not run (segments not checked)` | The segments could not be planned. |

The recheck is information only and does not change the exit code. Run it
after an upgrade, and whenever the log's history is in doubt: it is the one
check that catches a forgery that was re-hashed along the whole chain and made
internally consistent in a segment applied as recorded (see H21 in
`docs/safety/hazard-log.md`).

### Old single-instance servers

A server from before multi-instance support holds the database's instance
lock exclusively. It and the new instances exclude each other, in both
directions: a new instance is refused while an old server runs, and an old
server is refused while any new instance runs. Move to the new build by
stopping the old server first, as for the 0.2.0 to 0.3.0 upgrade.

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

## Isolations

Design: `docs/design/2026-12-02-permo-isolations-design.md`.
Safety requirements SR-ISO-001 to SR-ISO-008, hazards H22 to H25 (with their
residual risks) in `docs/safety/`. Every isolation command is signed (a fresh
signing ticket and the statement shown, as for permit steps) and recorded,
refusals included. The web app's Isolations screen does all of it; the HTTP
routes are under `/api/sites/{site}/` (see `GET /api/openapi.json`).

Grant the pack role `isolation-authority` ("Isolation authority") to the people
who define systems and plan, lock, verify and remove isolations
(`POST /roles`). Site admins may do the same. Under facility-maintenance 0.5.0
both need current Isolation authorisation training to do so (see
[Training](#training)). Reporting an isolation lost needs only a role at the
site, current training or not. A permit's holder may make it leave an isolation
with no role at all; anyone else needs the area authority role (held, current
training or not).

### Defining systems

A system is something that can be locked out: an LV board, a gas supply, a
chilled-water loop. `POST /systems` defines one: an id and a name, a free-text
kind (electrical, mechanical, process), the spaces it serves (space ids of the
site model, at least one), and its isolation points (at least one: an id, a
name, the space it is in, and how to isolate it, for example "Open breaker 2.4,
lock and tag"). Ids must not contain `:` or `,`. List every point that has to
be locked for the system to be dead: Permo has no partial isolation, so a
certificate is verified only with every point locked.

The served spaces are for display (the map's locked-out marking, "check here")
and for suggesting systems on the permit form; they block nothing by
themselves. A system that some isolation holds cannot be redefined or retired
(`SystemHeld`); `POST /systems/{system}/retire` takes one out of service once
nothing holds it, and defining the same id again brings it back.

Permits name their systems by hand when created: `systems: [{ system, need }]`,
need `isolated` (the work needs it dead) or `live` (the work needs it
running, for example testing). A permit type the packs mark
`isolation = "required"` (electrical work and gas-line work in the facility
pack) cannot be requested without at least one system needed isolated
(`IsolationRequired`). Whether a permit needs this is fixed when it is
created, by the pack version active then: activating a later pack version
does not change it for permits already created. Nothing checks that the list
is complete: the area authority's approval is that check.

While any certificate is not removed, activating packs that do not define
every isolation statement is refused (`IsolationStatementsMissing`): a loss
report, a leave and a removal must stay signable. Remove every certificate
first to move to packs without isolations.

### The certificate lifecycle

1. **Plan** (`POST /certificates`, isolation authority): an id and the systems
   to lock out. The certificate is a Draft and snapshots the systems' points.
2. **Lock** each point (`POST /certificates/{id}/locks`, one signed request
   per point, so the record shows who locked what and when). The certificate
   holds its systems from its first locked point: from then on, work needing
   one of them live is Red, and an Active live-need permit is suspended, also
   one active under an emergency override. An override cannot cover live work
   on a locked-out system: it is refused (`SystemLockedOut`) and not offered;
   an emergency live test under a lockout needs the isolation removed first.
   When the last point is locked it is Applied.
3. **Verify** (`POST /certificates/{id}/verify`): the authority has tested the
   system dead. The same person who locked may verify.
4. **Join** (`POST /permits/{permit}/isolations`, the permit holder, signed):
   a permit joins a Verified certificate covering a system it needs isolated,
   before Issue. Issue and Resume, and an emergency override, are refused
   (`IsolationNotVerified`) until every system the permit needs isolated is
   under a Verified certificate it has joined. Several permits may join one
   certificate.
5. **Leave** (`DELETE /permits/{permit}/isolations/{id}`, signing fields in
   the JSON body; the holder or an area authority): allowed before the work
   starts and once it is complete (Awaiting close), not while it is under way
   (`LeaveNotAllowed`). A Lost certificate may be left in any permit state
   (Active, Suspended and the rest), so suspended work can move to a fresh
   isolation. A permit reaching Closed, Cancelled or Rejected leaves
   its certificates by itself. An Expired permit keeps them until it is closed:
   the crew may still be on the equipment.
6. **Remove** (`POST /certificates/{id}/remove`, isolation authority): the
   system may return to service. Refused while any permit is joined
   (`PermitsJoined`).

`GET /isolations` lists the systems (with the certificates holding each) and
the certificates (state, points with who locked each, who verified, the
permits joined, a loss report). The permit view gives, per system, which
certificate covers it, which the permit joined, and whether the gate is
satisfied.

### A lost isolation

When an isolation can no longer be relied on (a lock or tag missing, a breaker
found closed, a valve found open), anyone with a role at the site reports it:
"Report lost isolation" on the certificate, or from "Check here" on a phone in
any space the system serves (`POST /certificates/{id}/lost` with a reason: what
was found, no personal data; it stays in the log). The report is never refused
for a known certificate, but it is signed: the reporter re-enters their
password. Someone who cannot sign (forgotten password, throttled) stops the
work by other means and tells an isolation authority.

The report makes the certificate Lost and suspends, by the system, every
joined permit that is Active or active under an override ("Isolation ISO-2
reported lost: ..."). A Lost certificate still holds its systems: the plant
state is unknown, so work needing them live stays Red. To restart work:

1. make the plant safe on site, then plan, lock and verify a fresh certificate
   over the same systems (several certificates may hold one system);
2. each suspended permit leaves the lost certificate (allowed while
   suspended) and joins the fresh one; Resume is refused while a permit is
   still joined to a Lost certificate (`JoinedToLostIsolation`);
3. once no permit is joined to it, remove the lost certificate.

Reporting the same certificate again, or one that holds nothing, is accepted
and changes nothing. Permo sees only what people sign: it cannot notice a lost
isolation itself, and work that never named the system is not suspended.

## Gas tests

Design: `docs/design/2026-12-05-permo-gas-tests-design.md`.
Safety requirements SR-GAS-001 to SR-GAS-013, hazards H26 to H29 (with their
residual risks) in `docs/safety/`. Recording a test and reporting gas are both
signed (a fresh signing ticket and the statement shown) and recorded, refusals
included. The web app's Gas tests screen does all of it, and "Check here"
offers "Report gas" in the chosen space; the HTTP routes are under
`/api/sites/{site}/` (see `GET /api/openapi.json`).

Grant the pack role `gas-tester` ("Gas tester") to the people who test the air
(`POST /roles`); site admins may test too. Under facility-maintenance 0.5.0 a
passing test needs current Gas testing training (the admin's too, see
[Training](#training)); a failing or incomplete test does not. Reporting gas
needs only a role at the site, current training or not.

The gases, their limits and how long a pass counts come from the active rule
pack (facility-maintenance 0.4.0 and 0.5.0: oxygen at least 19.5 and at most 23.5 % vol,
flammable gas below 10 % LEL, hydrogen sulphide below 5 ppm, carbon monoxide
below 20 ppm; a pass counts for 120 minutes). Permo applies them exactly; a
competent person must check that they suit the site before the pack is
activated. Permo keeps no calibration record: the instrument is free text, and
the tester signs that it was calibrated.

### Recording a test

`POST /gas-tests` (gas tester): the space (a room: a leaf space of the site
model; a level or the site only under a pack that marks floors, see
[Reporting gas](#reporting-gas), otherwise `UnknownSpace`), the instrument, and
what it read for each gas, as decimal strings with at most three decimals
("19.5", "0", "14.25"; anything else is `400`). The server records the time
and the id (`GT-1`, `GT-2`, ...): the tester cannot enter either, so a pass
cannot be backdated past a newer fail. The result is worked out against the
pack's limits when it is recorded:

- **Pass**: every gas read, all within limits. The room is clear, and the test
  counts as evidence until its "clear until" time.
- **Fail**: some reading outside its limit. The room's air is unsafe, for the
  hazard each failed gas raises (flammable gas: flammable atmosphere; hydrogen
  sulphide and carbon monoxide: toxic atmosphere; oxygen: deficiency or
  enrichment). A fail is recorded even while work relies on the room.
- **Incomplete**: a gas left out and no reading failed. It changes nothing: it
  neither clears unsafe air nor counts as evidence. Test every gas.

Confined-space entry (and any permit type the pack marks
`gas_test = "required"`, read from the pack version the permit was created
under) carries a `gas-test` control that only test evidence satisfies: nobody
confirms it by signature (`EvidenceLinked`). The control holds while every room
the work overlaps is clear with a pass still valid; Issue and Resume are
refused until then (`ControlsNotConfirmed`), and the permit view lists each
room's test and the rooms no pass covers. A permit spanning two rooms needs a
pass of each, and its control lasts until the earlier one ends. Work any part
of which is outside the rooms of the model (a corridor or open floor the model
does not map as a room) can never be covered: the permit view says "Part of the
work is outside the mapped rooms" and Issue explains why it is refused.

The emergency override needs the same evidence (`GasEvidenceMissing`), and not
only for a `gas-test` control already on the permit: when the matrix makes the
work conditional on a gas test (hot work beside a confined-space entry, for
example), the override needs that test too, even when the work is Red for
another reason (an area closure, say) and so lists no controls. The override
attaches the control and is refused, naming the rooms no pass covers, until a
gas tester records a pass of each; a refused override changes nothing. Work
already overridden is held to the same rule: when a confined-space entry starts
beside it (while it is still Red), it gets the `gas-test` control at once and
is suspended by the system in that same command unless a pass covers its rooms
("gas test no longer valid: ..."); test the rooms, then the issuer resumes it.

When work outside the rooms gains a `gas-test` control (it is created as a
confined-space entry, or a confined-space entry starts beside it), it can never
be issued, resumed or overridden, and running work is suspended ("gas test no
longer valid: part of the work is outside the mapped rooms"). Cancel the permit
and create it again with its volume drawn inside the rooms (or have the site
model extended to map the area as a room); then test the rooms it covers.
Containment is exact for box rooms. A room modelled as a non-convex prism (an
L shape) never counts as containing any work, so work there can never be
covered: model such a room as convex rooms (an L as two boxes).

When the pass stops counting (at its "clear until" time; a pass ending exactly
now no longer counts), every permit relying on it is suspended, overridden ones
included ("control expired: gas-test" or "gas test no longer valid: ..."): by
the site clock's tick, or earlier by the first command after that time that
syncs gas evidence (a successful permit transition, an override, a gas test or
report, pack activation, closing or reopening an area, an isolation command
that changes what is locked out). Confirming a control, creating a permit, a
check and granting or revoking a role do not. Test again, then the issuer
resumes the work. Plan retests before the 120 minutes run out. The web app
shows a pass as expired, and a room as not covered, once its time has passed
on the device's clock, without waiting for the server.

### Reporting gas

Anyone with a role at the site who smells, sees or measures gas reports it:
"Report gas" on the Gas tests screen, or on "Check here" in the chosen space
(two steps on a phone). `POST /gas-reports`: the space, the gases (at least
one) and a note (what was noticed, no personal data; it stays in the log). The
report is never refused for a known space and gas, but it is signed: the
reporter re-enters their password. Someone who cannot sign (forgotten password,
throttled) stops the work by other means and tells a gas tester or the area
authority.

A report may name a level or the whole site: every room beneath it becomes
unsafe, each to be cleared by its own test. A reported gas raises the hazards
of both its limits (a report of oxygen raises deficiency and enrichment).
Under facility-maintenance 0.5.0 (the gas pack sets `[gas_test] mark_floor`)
the level or site itself is marked too, over its whole shape, so corridors and
open floor the model does not map as rooms are covered (SR-GAS-013); a site
report marks the site and its rooms, not the levels between. The floor marking
clears only with a complete passing test of that same level or site: the Gas
tests screen offers "Floors (levels and the site)" in its space list. Test the
rooms and the floor: until the floor passes, sensitive work anywhere on it,
rooms included, stays Red even when every room has its own pass. A floor pass
is never evidence for a permit; each room of the work still needs its own.
Under packs without `mark_floor` (0.4.0 and older) only the rooms are marked
and a level cannot be tested, except one already carrying a marking from an
earlier `mark_floor` pack, which stays testable so it can be cleared.

### Unsafe air

An unsafe room's air reaches as far as the pack says for its hazards (for a
flammable atmosphere: 15 m across, 3 m up and one floor down; a toxic
atmosphere: 10 m across and one floor down; oxygen: the room only). Within
that reach:

- new work sensitive to the hazard is Red, with the reason "Unsafe air:
  Flammable gas 14 % LEL in Level 1 plant room (test GT-3)" (or "Gas reported
  in ... (report GR-1)");
- active work sensitive to it is suspended by the system, and overridden work
  too: an emergency override never covers unsafe air (`AtmosphereUnsafe`).

Which work is sensitive is pack data: in facility-maintenance 0.4.0 every work
type is sensitive to toxic air and oxygen deficiency, hot work and electrical
work also to oxygen enrichment, and hot work, electrical work and
confined-space entry to a flammable atmosphere. The reach is a fixed distance,
not how gas spreads: ventilation, drains and ducts can carry it further.

The map marks an unsafe room with a gas symbol and wavy lines (never a verdict
colour) and says "Unsafe air" in the list of spaces; the Gas tests screen lists
every room's air.

An unsafe room's air is held on the site under the id `atmosphere:<room>`, so
area ids starting `atmosphere:` are reserved: closing an area under such an id
is refused (`400`, nothing recorded). For the same reason a new site's model
may not use ',' or ':' in a space id (site creation is refused with `400`);
sites created before this rule keep loading. A closure recorded under an
`atmosphere:` id before this reservation still stands and still takes that
room's atmosphere id: a fail or report of the room is refused as a duplicate
until it is reopened. Reopen such a closure (and close the area again under
another id).

### Clearing unsafe air

Only a complete passing test of the room clears it: make the room safe
(isolate the source, ventilate), then a gas tester records a test of every gas.
The pass clears all of the room's hazards at once, including those from other
people's reports. Suspended work stays suspended until the issuer resumes it.
A later fail or report makes the room unsafe again at once, whatever earlier
pass it had. Unsafe air never clears with time, and closing and reopening an
area does not touch it. While any room is unsafe, packs without the gases or
the gas statements cannot be activated (`GasStatementsRequired`), so the
clearing test stays recordable.

## Training

Design: `docs/design/2026-12-06-permo-competency-design.md`.
Safety requirements SR-CMP-001 to SR-CMP-010, hazards H30 to H32 (with their
residual risks) in `docs/safety/`. Recording and withdrawing training are
signed (a fresh signing ticket and the statement shown) and recorded, refusals
included. The web app's People screen does both; the HTTP routes are under
`/api/sites/{site}/` (see `GET /api/openapi.json`).

The rule pack says which training each role needs and for how long it counts.
facility-maintenance 0.5.0:

| Course | Needed by | Counts for |
|--------|-----------|------------|
| Permit issuer authorisation (`permit-issuer`) | role `issuer` | 24 months |
| Gas testing (`gas-testing`) | role `gas-tester` | 36 months |
| Isolation authorisation (`isolation-authorisation`) | role `isolation-authority` | 36 months |
| Fire watch (`fire-watch`) | role `fire-watch` | 36 months |
| Hot work (`hot-work`) | the holder of a hot-work permit | 36 months |
| Confined space entry (`confined-space-entry`) | the holder of a confined-space entry | 36 months |

These periods are typical, not a regulator's: a competent person should
confirm them for the site before the pack is activated. Packs without courses
(0.4.0 and older) require no training, and a site running one behaves exactly
as before.

Grant the pack role `competency-assessor` ("Competency assessor") to the
people who record training (`POST /roles`); it needs no training itself. Site
admins may record training too. Nobody records or withdraws their own
training, the admin included (`SelfRecording`): a site whose only admin is also
its only gas tester grants `competency-assessor` to a second person, who then
records the admin's training. Only the people who sign in Permo are checked;
crews who never sign anything are not. Records are entered by hand: there is no
link to an HR or learning system.

### Recording and withdrawing

`POST /training` (competency assessor or site admin): the person, the course,
the day it was passed (`YYYY-MM-DD`, not in the future), the certificate
reference (not blank, at most 200 characters) and, optionally, the last day it
counts. Without one, the record counts through the pass day plus the course's
months, less a day (passed 10 April 2026, Gas testing: through 9 April 2029);
an earlier last day is allowed, a later one is refused (`BadTrainingDates`).
The server gives the record its id (`TR-1`, `TR-2`, ...) and records who
recorded it and when. A record is never edited or deleted: a mistake is
withdrawn and recorded again. A renewal is a new record; any current record of
a course counts.

`POST /training/{record}/withdraw` (competency assessor or site admin, held,
current training or not): a reason (not blank). Use it after an incident, a
revoked certificate or a mistake. It is refused only for an unknown or already
withdrawn record, the trainee withdrawing their own (`SelfRecording`), or a
caller who is neither a competency assessor nor a site admin (`Forbidden`).
Withdrawing is risk-reducing.

The certificate reference and the reason often identify a person, so they are
kept out of the log: the event carries only a salted SHA-256 of each, and the
text is kept in an erasable table, shown only to the record's subject,
competency assessors and site admins. Erasing a person blanks their texts and
keeps the record.

`GET /people` (anyone with a role at the site) lists each person's roles,
whether each can be used and the courses missing for it, and their records:
current, expiring (within 30 days), expired or withdrawn. The People screen
shows the same, newest first, and Me shows your own training.

### What a lapse stops

A record counts from its pass day through the whole of its last day (UTC).
Sites have no time zone, so the days are UTC days: at a site east of UTC a
record still counts for up to about 14 hours into the local day after its last
day, and a pass dated "today" in local time can be refused early in that local
day (`BadTrainingDates`, a pass in the future) while UTC is still on the day
before; west of UTC a record stops counting in the local evening of its last
day. Where a regulator's date is strict, enter a last day one day earlier;
record a same-day pass later in the day (hazard log residual (ak)).
When a person's training for a role is not current (expired, withdrawn or
never recorded) they keep the role, but they cannot use it for anything that
starts or continues risk: issuing, resuming, approving, confirming a control,
passing a gas test, planning, locking, verifying or removing an isolation, and
so on. The refusal names the course (`TrainingNotCurrent`, "Your gas testing
training expired on 9 November 2026. Needed for the gas tester role."), and the
step is not offered: where Issue, Resume or Accept handover would be, the permit
says why ("Issue is refused: Your training for the Issuer role is not current:
Permit issuer authorisation."; or the holder's missing course), and the screen
re-reads the permit the moment a course runs out.

A lapse never stops anyone stopping work. With training lapsed, a person can
still suspend, cancel, reject, complete or close a permit, close an area, make
a permit leave an isolation, report an isolation lost, report gas, record a
failing or incomplete gas test, and withdraw training.

The site admin's own actions (activating packs, granting and revoking roles,
recording and withdrawing training for others) need no training, so a site
can always get started. The admin stands in only for the pack roles whose jobs
it could always do: gas tester (recording a gas test), isolation authority (the
isolation steps) and area authority (closing and reopening an area). When such
a role requires training, the admin needs it current like anyone else (a
passing gas test needs Gas testing, an isolation step Isolation
authorisation), and the log records them in that role; after a lapse they can
still stop work in it (a failing gas test). The stand-in counts only in those
jobs: an admin with the area authority's training but no `area-authority`
grant can close and reopen areas, yet is refused (`Forbidden`) approving,
rejecting, cancelling, suspending or closing a permit, confirming a barrier,
and making someone else's permit leave an isolation. Every other pack role, issuer,
fire watch, override authority and requester among them, needs a grant, the
admin's included: training alone gives the admin nothing, so an admin with
current Permit issuer authorisation but no `issuer` grant is refused Issue
(`Forbidden`). Grant the role to the admin if they are to issue.

A permit's holder needs the training its type lists (hot work, confined-space
entry) at Request, Issue, Resume, when a handover is accepted (the new holder),
and for an emergency override (`HolderTrainingNotCurrent`). Which courses is
fixed when the permit is created, from the pack it is created under.

A lapse does not touch work already running or already signed: an Active
permit whose holder's or issuer's training runs out keeps running, and a gas
test, lock or approval made while the signer was current stays valid. Once
such work stops (suspended for any reason) it cannot be resumed or handed back
to an untrained holder. Plan renewals before they run out: the People screen
and Me show "Expires in n days" for the last 30 days.

Activating a pack that adds course requirements is allowed. Before activating
one, ask the server who would lose the use of a role:
`POST /packs/activate/preview` (site admins) with the packs to activate. The
web app has no activation screen, so this is API only. Record the training
first, then activate.
