# Permo Engine Upgrades by Upgrade Event (part 2 of the server hardening work): Design

**Status:** approach chosen by the owner on 2026-12-01 ("B, upgrade event").
**Builds on:**
- `2026-11-22-permo-platform-design.md`: §10 (the event log: tamper evidence, and "replay must reproduce the recorded outputs exactly"), §15.4 (change after approval: automatic re-check, system suspension) and §15.11 (certification readiness).
- `2026-11-24-permo-multi-instance-design.md`: §11.4 (versions are never mixed; upgrades are "stop all, then start" until this plan).

## 1. Intent

Every site's log begins with `SiteCreated`, which records the engine version (`ENGINE_VERSION`, now `0.2.0`). Opening a site replays every event. Each recorded command is re-executed, and the produced event must encode exactly as recorded. A different engine version is refused outright (`ReplayError::EngineVersion`).

The result is that a new Permo release cannot open any existing site, and any change to decision logic would make old events diverge. Upgrades are impossible without rewriting history, which the hash chain forbids.

This design lets the engine move forward while keeping the log tamper-evident and every decision accountable to the engine that made it.

**Success:**
1. A release with a new engine version opens existing sites, records the upgrade, re-checks every live permit under the new engine, and carries on.
2. `permo verify` still proves the whole log's integrity, and can report which old decisions the new engine would decide differently.
3. Instances on the old and new versions may run side by side during a rollout. A site never takes writes from two engine versions.

## 2. Goals, non-goals, anti-goals

**Goals**
1. A new event, `EngineUpgraded`, marks where a site moved to a newer engine.
2. Replay is segmented by engine version:
   - events after the last `EngineUpgraded` (or after `SiteCreated`, when there is none) under the running version are re-executed and must match exactly, as today;
   - events recorded under an older version are applied as recorded.
3. The upgrade re-checks every live permit under the new engine, and its results are recorded in the `EngineUpgraded` event. A permit the new engine judges unsafe is suspended by the existing §15.4 machinery, so the upgrade fails closed.
4. Rolling upgrades: mixed versions may run together when the newer one knows the older one. An older instance stops serving a site the moment it sees that site upgraded past it.
5. `permo verify --recheck` re-runs the older events under the new engine and reports differences as information, never as a failure.

**Non-goals:**
- Event schema migration. Bodies stay decodable: schema changes are additive only, and `SCHEMA_VERSION` stays 1.
- Downgrades.
- Changing recorded history.
- The pack format's own versioning (packs stay pinned by hash).
- The hosted control plane, webhooks and stream caps.

**Anti-goals** (failure even if it "works"):
- A permit stays active after an upgrade although the new engine would refuse it, and nothing re-checked it.
- A site takes a write from an older engine after it was upgraded.
- An older binary opens a log containing events from an engine it does not know.
- A tampered old event passes because it is "applied as recorded".
- Verification silently drops the old segment.

## 3. Approaches

- **A. Keep every old engine compiled in.** Re-checking is perfect forever, but every release must carry and maintain all previous decision code. Not chosen.
- **B. An upgrade event, with older segments applied as recorded (chosen).**
- **C. Drop the version check.** Any change to decision logic makes old sites unopenable. Not chosen.

## 4. Design

### 4.1 Versions

- The binary knows an ordered list of engine versions, `ENGINE_HISTORY` (oldest first), ending with `ENGINE_VERSION`.
- A version the binary does not know, or one newer than its own, is refused (`ReplayError::UnknownEngine`). That covers downgrades and logs from the future.
- A site's **effective engine** is the version named by its latest `SiteCreated` or `EngineUpgraded` event.

### 4.2 The `EngineUpgraded` event

`EngineUpgraded { from, to, now, rechecks }`.
- `from` is the site's effective engine before the event; `to` is the running `ENGINE_VERSION`.
- `now` is database time, as for every event.
- `rechecks` are the re-check results of every live permit under the new engine, recorded with the same DTO a tick or pack activation uses.
- It is a system event with no actor and no signature, like `Ticked`.
- **When it is recorded:** when an instance whose engine is newer than a site's effective engine opens that site, before serving it. It goes through the normal locked write (site lock, catch-up, database time, chain, NOTIFY).
  - If another instance already upgraded the site, catch-up applies that event instead, and nothing is recorded twice.
  - A site that is not opened stays on its old engine until it is.
- **Replaying the event** re-executes it under the running engine when the running engine is `to`, so the re-check must reproduce exactly, as with any event.

### 4.3 Replay by segment

The events are split at each `EngineUpgraded`.

**The current segment** is everything after the last version marker, when that marker names the running engine. It replays exactly as today: re-execute, then compare.

**Older segments** are applied as recorded. Each event's recorded inputs and outputs (outcome, decision, `changed`, `rechecks`, signature) drive the state directly, through a "recorded apply" path in `SiteState`. That path:
- performs exactly the state changes the recorded outputs describe: permit states, decisions, controls, activities, roles, areas, packs, `seq` and `last_now`;
- never consults the engine's decision logic;
- still validates the hash chain and schema, and the event's internal consistency: a recorded transition must be legal from the permit's recorded state under the lifecycle, a recorded `changed` permit must exist, and similar checks;
- refuses an inconsistent event with `ReplayError::Inconsistent { seq, reason }`, fail-closed.

Where the body records only inputs and the state needs a value the old engine computed but did not record, the recorded-apply path may keep it unset. In that case the upgrade's full re-check (§4.2) is the point where the new engine recomputes it. **The builder must list every such field** and confirm the upgrade re-check covers it. If one is not covered, the event body gains it as an additive field from now on, and older logs then rely on the upgrade re-check.

**Pack pins** resolve exactly as today, by hash. A pinned pack the new engine cannot load stays a `ReplayError` (fail-closed), with a clear message naming the pack and the engine.

### 4.4 Mixed versions and rolling upgrades

The multi-instance rule changes:
- **SR-SRV-017** becomes: a starting instance is refused when a live peer runs an engine version that the starting instance does not know (it is not in its `ENGINE_HISTORY`), or that is newer than its own.
  - A newer instance starts alongside older ones that it knows.
  - An older instance cannot start while a newer one runs.
- **An older instance that catches up to an `EngineUpgraded` past its own version** must not apply it (it can't).
  - Its site actor stops serving that site: writes and reads answer `503 upgraded`, live streams end with `event: unavailable`, `reason: "upgraded"`.
  - Its readiness endpoint reports "draining" once any of its sites is upgraded past it, so load balancers move traffic away.
  - It never quarantines because of this, and it never writes to the site again.
- **Rollout:**
  1. Start the new instances. They upgrade sites as they open them, which with today's "open every site at startup" means all of them, quickly.
  2. The old instances drain.
  3. Stop the old instances.

### 4.5 Verification

- `permo verify` (CLI) and the server's `/verify` keep checking the full chain.
- They report the segments: version, range of `seq`, applied as recorded or re-executed.
- `permo verify --recheck` additionally re-executes the older segments under the running engine. It reports each event whose produced output differs, with `seq`, kind and a short diff. This is informational only; the exit code stays 0 unless the chain or the current segment fails.

### 4.6 Version bump and test strategy

- This plan moves `ENGINE_VERSION` to `0.3.0`, which is the first real upgrade. `ENGINE_HISTORY` is `["0.2.0", "0.3.0"]`.
- The decision logic does not change in this plan. The bump exercises the machinery: every existing demo, e2e and test log is an `0.2.0` log that must upgrade cleanly.
- A test-only engine variant (behind the existing `test-seams` / `test-faults` gating, never in release builds) decides one case differently. It is used to prove four things:
  - the upgrade re-check suspends a permit the new engine refuses;
  - `--recheck` reports the difference;
  - the old segment still opens;
  - a tampered old event is refused.

## 5. Safety requirements

New rows in `docs/safety/requirements.md`, traced to tests:

| Id | Requirement |
|---|---|
| SR-ENG-0xx | Events recorded under an older engine version are applied as recorded, with the hash chain, schema and internal consistency checked. They never pass unchecked. |
| SR-ENG-0xx | The first opening of a site under a newer engine records `EngineUpgraded`, which re-checks every live permit under the new engine. Permits the new engine judges unsafe are suspended. |
| SR-ENG-0xx | A log naming an engine version the binary does not know, or one newer than its own, is refused. |
| SR-SRV-017 (revised) | Mixed versions per §4.4. An older instance never writes to a site upgraded past it. |

The hazard log gains an entry for "an upgrade changes a decision silently", mitigated by the upgrade re-check and `--recheck`.

## 6. Left to the builder

- How the "recorded apply" path is structured in `permo-events`.
- The exact `Inconsistent` checks, beyond the ones listed in §4.3.
- How the older instance's actor stops.
- The readiness endpoint's shape. Use the existing health route if there is one; otherwise add `/api/ready`.
- The diff format for `--recheck`.

## 7. Calls made in this design (check these; §8 adds more)

1. **The upgrade happens on first open, which today means at startup.** The alternatives were on the first write, or on an admin command; on first open is simplest and keeps every site on one engine.
2. **Older segments are applied as recorded,** with consistency checks, not re-proved. Their re-proof is the informational `--recheck`.
3. **The upgrade re-checks every live permit,** and the existing re-check and suspension machinery handles the result.
4. **Older instances drain** (`503 upgraded`, readiness "draining") rather than crash or quarantine.
5. **Version `0.3.0` with no decision change** in this plan, so the machinery is exercised safely.

## 8. Rules settled after design review (these supersede §4 where they differ)

1. **Two kinds of upgrade, declared by the new engine.**
   - Each entry of `ENGINE_HISTORY` states whether the running engine **replays it exactly**, meaning it is decision-equivalent and command-equivalent.
   - **Exact upgrades:** the older segment is re-executed and compared, exactly as today. Old decisions are therefore re-proved by the new engine, and a `Divergence` is a failure as before.
   - **Breaking upgrades:** only these use "recorded apply". It applies to an engine that declares the old version not exact.
   - The first upgrade, `0.2.0 → 0.3.0`, is exact. 0.2.0 logs keep full re-proof.
2. **Breaking upgrades never need the old rules.**
   - From `0.3.0` on, every event body gains an additive field `effects`: the resulting state the event produced. That covers each touched permit's new state and decision, controls, the activities added or removed (with their reach), the roles and areas changed, the active packs, and the signer's resolved role.
   - `effects` is computed from the state difference before and after execution, and replay compares it like any other field.
   - Recorded apply of a breaking older segment reads `effects` only. It does not run the permits module, the runtime or the engine.
   - A breaking upgrade over a segment without `effects` (0.2.0 events) is refused. Such a release must first pass through an exact upgrade, which records `effects` from then on.
   - The permits module and runtime are therefore not frozen. The engine version still covers every change to command semantics, as `lib.rs` says.
3. **Tamper evidence.**
   - For exact upgrades, nothing changes: re-execution still catches an internally consistent forgery.
   - For a breaking upgrade's older segment, a forgery that is re-hashed throughout and internally consistent is detected only by `verify --recheck`, which reports differences as information.
   - That residual is recorded in the hazard log. Anchoring the chain head outside the database (for example a periodically exported, signed head) is a separate later item.
   - The required test tampers in two ways:
     - a payload without re-hashing, which must be refused;
     - a re-hashed, internally inconsistent `effects` (a transition illegal from the recorded state), which must be refused as `Inconsistent`.
4. **Only the server's site actor writes `EngineUpgraded`.** It does so through its normal locked write, on an instance that is not fenced.
   - **Read-only openers** (the CLI's `events replay`, the scenario runner's replay, `replayed_roles`, the service's reload): replay the log as it is, including any recorded `EngineUpgraded`. They never record one.
     - A site still on an older exact engine opens normally, because exact replay works.
     - A site on an older breaking engine opens through recorded apply, read-only.
   - **A fenced instance** does not upgrade. It serves such a site read-only until it is unfenced. It already refuses all writes.
   - The service's `open` therefore gains no write. A separate `SiteService::upgrade()` performs the locked write, and the actor calls it right after opening.
5. **The first rollout is "stop all, then start".**
   - 0.2.0 cannot decode `engine_upgraded`, and it has no drain logic.
   - `ENGINE_HISTORY` marks a minimum **rolling-capable** version, `0.3.0`. A starting instance refuses any live peer older than that, as well as peers it does not know.
   - Rolling upgrades with draining (§4.4) apply from `0.3.0` onwards, and the tests exercise them with the test-only engine variant.
   - No 0.2.x bridge release.

## 9. Checkpoints (decided while building, 2026-12-01)

Without them, no site that has been through an upgrade could open under the first breaking release. There are two reasons:
- 0.2.0 events carry no `effects`;
- an `EngineUpgraded` whose target the new engine sees as breaking cannot be re-executed.

So `EngineUpgraded` gains a last, mandatory field, `checkpoint`: a canonical snapshot of the whole site state after the upgrade, in id order. It holds:
- the packs;
- the roles;
- every permit, including terminal ones;
- every activity, with its reach;
- `last_now`, `seq` and the engine.

**Proof.** Whenever the upgrade event is re-executed, under a current or exact engine, its checkpoint is recomputed and compared byte for byte. Each checkpoint is therefore proven by full re-execution for as long as its engine can replay the history before it.

**How a breaking engine opens a site:**
1. Start from the checkpoint of the latest upgrade before the upgrade into the running engine (or from `SiteCreated`).
2. Replay the one segment in between: re-execute it if its engine is exact, or use recorded apply from its per-event `effects` if breaking.
3. Re-execute the upgrade into the running engine, and compare its checkpoint.
4. Replay the current segment as usual.

**What checks the older prefix:**
- Everything before the starting checkpoint is checked by the hash chain only, plus `verify --recheck` as information. `verify` reports "prefix to seq N: chain only".
- A loaded checkpoint is checked for well-formedness:
  - unique ids;
  - every live permit has its gated activity, and no terminal permit does;
  - signature roles are known to the packs;
  - pins resolve and hash-check;
  - `seq` and `last_now` match the event.

**Per-event `effects` remain,** and are needed for the one segment between checkpoints.

**Residuals** go in the hazard log next to §8.3's:
- a checkpoint forged with a full re-hash after it;
- recorded apply's dependence on the current hazard geometry. A geometry-changing engine must treat the recorded reach as authoritative and re-derive activities at its upgrade.

**Live streams** send a summary of `engine_upgraded`, never the raw checkpoint.
