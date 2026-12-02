# Permo isolations (lockout/tagout) — design

Date: 2026-12-02. Status: draft for owner approval.
Parent: `2026-11-22-permo-platform-design.md` (§9 WIP list item 1, §15.2 controls, §15.4 re-checks, §15.9 overrides).

## 1. Intent

Before anyone works on equipment, its energy sources are locked off, and the locks are recorded on an isolation certificate. Permo should make that part of the permit, so that what the certificate says and what the permits allow can never disagree.

The owner confirmed three failures to prevent (2026-12-02):

1. **Work on equipment that isn't locked off.** A permit that needs an isolation cannot be issued, or resumed, until a verified certificate covers it.
2. **Re-energising under a live permit.** A certificate cannot be removed while a permit relies on it. If a lock is lost anyway (someone pulls it), recording that is never refused, and every permit relying on it is suspended at once.
3. **Live work on a locked-out system.** Work that needs a system energised (testing, commissioning) is Red while any certificate holds that system. Other work that needs the system dead shares the lockout (group lockout) rather than being blocked.

Why now: this is the first safety module since v1. It is also the first real use of the engine-upgrade path (new commands and events).

## 2. Goals, non-goals, anti-goals

**Goals**
- Sites define **systems** (for example "LV board 2", "Chilled water loop B") with their **isolation points** (breaker, valve) and the spaces each system serves.
- **Isolation certificates** cover one or more systems, carry a signed record of each point locked, and are verified (zero-energy test) before they count.
- Permits name the systems they work on and whether they need each one **isolated** or **live**. Pack permit types can require isolation.
- **The issue/resume gate:** every system the permit needs isolated is covered by a Verified certificate that the permit has joined.
- **Group lockout:** many permits may join one certificate. The certificate cannot be removed until every joined permit has left it.
- **Loss of isolation** is always recordable and suspends every joined permit (system suspension, §15.4).
- **Live-need conflict:** a permit needing system S live is Red while any held certificate covers S, through the normal decision path (Decision with a reason), so re-checks and suspension work as today.
- The web app shows systems and certificates, adds isolation to the permit form and detail, shows locked-out spaces on the map, and shows locked-out systems on the phone "check here" screen.
- Safety records: new hazards, `SR-ISO-*` requirements with tests, operations doc.

**Non-goals (later)**
- Partial isolation of a system (a subset of its points). A certificate locks every point of every system it covers.
- The order in which points are isolated, isolation sequences and switching programmes.
- Physical lock serials, lock boxes, key safes, hardware integration.
- Working out automatically which systems a permit touches from geometry. The permit names them. The form may suggest systems that serve spaces the permit's volume touches.
- Time-based expiry of certificates. An isolation stays until it is removed.
- Gas tests (`mod-gas-tests` is next on the list) and live sensor feeds.
- Importing systems from drawings or plant models.

**Anti-goals** (failure even if it "works")
- A permit issued or resumed while a system it needs isolated is not covered by a Verified certificate it has joined.
- A certificate removed, or shown as removable, while a permit is still joined to it.
- A lost-isolation report refused for any reason other than malformed input.
- A permit still Active after its certificate was reported lost.
- Live work recorded as Green on a system that is locked out.
- A certificate shown as Applied when one of its points has no signed lock.
- Old site histories (no isolations) replaying differently.

## 3. Constraints

- Pure Rust; new module crate `modules/permo-mod-isolations`, following the existing module pattern (`permo-mod-zones`, `permo-mod-permits`).
- Every new state change is a command and an event in the hash-chained log, with `effects` recorded (engine ≥ 0.3.0 rules).
- The engine moves to **0.4.0**. New commands do not change how existing events replay, so 0.3.0 segments stay `Exact` in `ENGINE_HISTORY`. Opening a 0.3.0 site under 0.4.0 records `EngineUpgraded` as today.
- Pack schema changes are backward compatible: old packs (no isolation fields) stay valid and behave as today.
- Signing follows the existing rules: re-authentication tickets, per-action statements in the pack (ruling S21/S22: statement texts shared across active packs must match).
- Risk-reducing commands are never refused by the effects guard (engine-upgrade ruling). Reporting a lost isolation is risk-reducing.
- Multi-instance rules hold unchanged: commands run under the site lock against caught-up state.

## 4. Approaches considered

| | Approach | Trade-off |
|---|---|---|
| **A — chosen** | Isolation certificates as real records: systems with points, certificates with per-point signed locks, permits joining certificates, gate and conflict rules in a new module | Meets all three goals; most work (engine, pack, demo site, web) |
| B | A signed `isolation-confirmed` control with a free-text certificate number | Small; meets goal 1 and part of 2; no systems, no cross-floor reach, no goal 3 |
| C | Systems drawn as spaces; an isolation is a kind of closed area | Cheap for goal 3; blocks the permit's own work, no group lockout, overloads closed areas |

The owner picked A (2026-12-02).

## 5. Model

### 5.1 Systems and points

```
System { id, name, kind, serves: [SpaceId], points: [IsolationPoint] }
IsolationPoint { id, name, space: SpaceId, method }   // method: free text, e.g. "Open breaker 2.4, lock and tag"
```

- Defined by command `DefineSystem` (create or replace), signed by `isolation-authority`. *Designer's call:* systems live in the event log, not the site model file. That works for existing sites with no change to `SiteCreated`.
- `kind` is free text for display (electrical, mechanical, process); it carries no rules in v1.
- At least one point and one served space. Point and served-space ids must exist in the site model.
- Replacing a system is refused while any certificate covering it is not Removed. A Draft certificate snapshots the points when applied (§5.2), so a later redefinition cannot change what a held certificate locked.
- `RetireSystem` hides a system from new permits and certificates; it is refused while the system is held.

### 5.2 Certificates

```
Certificate { id, systems: [SystemId], points: [PointLock], state, joined: [PermitId], history }
PointLock { system, point, locked_by: Option<ActorId>, locked_at: Option<Timestamp> }
state: Draft → Applied → Verified → (Removed | Lost)
```

| Command | Who signs | Effect |
|---|---|---|
| `PlanIsolation { certificate, systems }` | isolation-authority | Draft certificate; points snapshotted from the systems |
| `LockPoint { certificate, system, point }` | isolation-authority | Records one signed lock; when every point is locked → Applied |
| `VerifyIsolation { certificate }` | isolation-authority | Zero-energy test done → Verified. Refused unless Applied |
| `JoinIsolation { certificate, permit }` | permit holder | Group lockout: the permit's "personal lock". Refused unless the certificate is Verified, covers at least one system the permit needs isolated, and the permit is not Closed/Cancelled/Rejected/Expired |
| `LeaveIsolation { certificate, permit }` | permit holder or area-authority | Allowed when the permit is Draft, Requested, Approved or AwaitingClose (the holder declared the work complete). Never while Active, ActiveOverridden, Suspended or Expired, except that leaving a **Lost** certificate is allowed in any state |
| `RemoveIsolation { certificate }` | isolation-authority | → Removed, from Draft, Applied, Verified or Lost. Refused while any permit is joined. Removing a Draft with some points locked records those points as unlocked |
| `ReportIsolationLost { certificate, reason }` | any actor with a site role | → Lost. Never refused except for malformed input or unknown certificate. Suspends every joined Active/ActiveOverridden permit (system suspension, reason names the certificate). Joined permits stay joined until they leave it (allowed even while Suspended); `Resume` is refused while the permit is still joined to a Lost certificate |

- A permit reaching Closed, Cancelled or Rejected leaves its certificates automatically, in the same event. *Designer's call (builder check):* **Expired does not release.** Expiry is set by the clock, not a person, and the crew may still be on the equipment (parent §7.5: the site is not assumed safe until closure is signed). An Expired permit keeps its certificates until it is closed.
- **Several certificates may hold the same system at once.** After a loss, a fresh certificate can be planned, locked and verified while the Lost one is still on record; the gate counts the fresh one.
- *Designer's call:* `LockPoint` is per point, so the record shows who locked what. Applying a whole certificate in one signature would hide a skipped point.
- *Designer's call:* verification may be signed by the same person who locked the points. A two-person rule is a pack option later.
- A certificate **holds** its systems from its first locked point (Draft with at least one lock), through Applied and Verified, and while Lost; *designer's call (builder check):* a partly locked system is already partly dead, so live work must turn Red from the first lock (Lost still holds: the plant state is unknown, so live work stays Red until someone removes the certificate formally).

### 5.3 Permits

- Isolation requirements are part of the permit's form, so `isolation = "required"` is read from the pack version the permit was created under (§15.4 pins forms to the permit's pack). *Designer's call (builder check):* permits already in flight when the new pack version is activated carry on as they are; new permits need isolation. The gate (below) applies to every permit that names Isolated systems, whatever its pack.
- `CreatePermit` gains `systems: [{ system, need: Isolated | Live }]` (default empty). Systems must exist and not be retired.
- Pack permit types gain an optional `isolation = "required" | "none"` (default "none"). With "required", `Request` is refused unless at least one system is named with `need = Isolated`.
- **Gate:** `Issue` and `Resume` are refused (`IsolationNotVerified { systems }`) unless every `Isolated` system is covered by a certificate in state Verified that the permit has joined. This sits beside the controls gate (§15.2) and runs after it.
- **Emergency override (owner decision 2026-12-02: never skips isolation):** the override command is refused (`IsolationNotVerified`) unless the same isolation gate passes. An override still covers Red verdicts and unconfirmed controls as today. On override expiry (ruling S11) the permit returns to its gate as today.

### 5.4 Conflicts and re-checks

- New constraint in the module: for a permit with `need = Live` on system S, if any certificate holds S, the decision is Red with reason "System S is locked out under certificate C". It runs in the normal engine evaluation of permits, so it appears in approvals, re-checks and the permit's decision. *Designer's call (builder check):* advisory `check` requests and the verdict map have no permit and name no systems, so the recorded `Check` command is unchanged (the engine's internal `CheckRequest` and gated activities carry the permit's live-need systems, empty for advisory checks); "check here" and the map list the systems locked out in a space instead.
- Re-check triggers (§15.4) gain: a certificate starts holding (first point locked) (live-need permits on its systems may go Red → Active ones suspended, Approved ones blocked) and certificate Removed (may clear blocks).
- Lost isolation suspends joined permits directly (§5.2), not through a verdict: the permit's own work did not become dangerous by the matrix, its protection disappeared.
- Spaces: certificates do not create hazard tags. *Designer's call:* the served spaces are used for display (map, check here) and for suggesting systems on the permit form, not for blocking. Blocking by space would block the permit's own crew and unrelated work in the same rooms.

## 6. Pack and site changes

- `facility-maintenance` pack, new version:
  - role `isolation-authority`;
  - statements for `define_system`, `retire_system`, `plan_isolation`, `lock_point`, `verify_isolation`, `join_isolation`, `leave_isolation`, `remove_isolation`, `report_isolation_lost`;
  - `isolation = "required"` on `electrical-work` (and `gas-line-work`, whose gas supply must be isolated).
- Pack schema: permit type `isolation` field; validation rejects unknown values.
- Demo site and seed: two systems (an LV board serving several spaces across levels, a gas supply serving the plant room), one Verified certificate joined by an electrical permit, so the demo shows the feature.
- Scenarios (`scenarios/*.toml`) gain isolation steps; new scenarios cover each anti-goal.

## 7. Web app

- **Isolations screen** (new sidebar entry): systems list (name, kind, points, served spaces, held or not) and certificates (state, points with who locked each, joined permits). Actions follow the commands in §5.2, signed through the existing signing dialog.
- **Permit form:** pick systems and isolated/live for each; systems serving spaces the volume touches are suggested first.
- **Permit detail:** isolation status per system (covered by certificate C, Verified, joined / not joined), Join and Leave actions; the gate reason when Issue/Resume is refused.
- **Map (2D and 3D):** spaces served by a held system get a "locked out" marking, a padlock symbol plus a pattern that is not a verdict colour, so it never reads as green or red.
- **Check here (phone):** lists systems locked out in the chosen space and live-need conflicts in the verdict reasons.
- **Report lost isolation:** reachable from the certificate and from check here, in as few steps as stop-work today.

## 8. Safety records

- Hazards: H22 work on equipment not isolated; H23 re-energising under live work; H24 live work on a locked-out system; H25 a lost isolation not acted on.
- Requirements `SR-ISO-001…`, each traced to tests (the trace check covers them).
- `docs/operations.md`: defining systems, the certificate lifecycle, lost-isolation handling.

## 9. Owner decisions

1. **Emergency override never skips isolation** (2026-12-02). An override covers conflicts with other work, never working on live equipment that should be dead. The isolation gate also sits on the override command.

## 10. Left to the builder

- Exact crate APIs, event and DTO names, error codes, HTTP routes.
- Where the module's constraint and re-check hooks plug in, following how `permo-mod-zones` closures and `permo-mod-permits` controls do it.
- Web component structure, within the existing shadcn style and blueprint map.
- Migration steps for the engine 0.4.0 history entry.
