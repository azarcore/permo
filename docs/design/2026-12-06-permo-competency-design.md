# Permo competency (training with expiry) — design

Date: 2026-12-06. Status: draft for owner approval.
Parent: `2026-11-22-permo-platform-design.md` (§15.5: "Competency/training with expiry is a WIP module (`mod-competency`) … When enabled, expired competency → Red"). Follows `2026-12-02-permo-isolations-design.md` and `2026-12-05-permo-gas-tests-design.md` in structure and rules.

## 1. Intent

Today Permo trusts anyone who holds a role. A gas tester whose gas-testing training lapsed last year can still record a passing test, and an issuer whose authorisation ran out can still issue. Roles never expire and Permo keeps no record of training.

This module records each person's training, with an expiry date, and makes every signed action check it. The failures it must prevent:

1. **A signed action by someone whose required training has lapsed** (or was never recorded). It is refused, with a plain reason.
2. **Work started under a holder who isn't competent.** A permit whose holder lacks the training its type needs cannot be requested, issued or resumed, or handed over to them.
3. **An untraceable "trained".** An investigator can always see which training record let a person sign, who recorded it, and its certificate reference.

The owner chose (2026-12-06) to check **only the people who sign in Permo**, not crews who don't use Permo, and **approach A**: training records as their own module.

## 2. Goals, non-goals, anti-goals

**Goals**
- Packs define **courses** (for example "Gas testing", valid 36 months) and which courses each **role** needs. Permit types can also name courses their **holder** needs.
- A competency assessor records a person's training at a site: course, date passed, expiry, certificate reference. Training can be **withdrawn** (for example after an incident).
- Every role check for a signed or role-gated action becomes: holds the role **and** every course that role needs is in date at that moment.
- The holder's courses are checked at Request, Issue, Resume and AcceptHandover.
- The web app shows each person's training, what expires within 30 days, and a plain reason when an action is refused for training.
- Safety records: new hazards, `SR-CMP-*` requirements with tests, operations doc.

**Non-goals (later)**
- Crew members who don't sign in Permo (the owner's choice).
- Syncing from an HR or learning system (approach C). Records are entered in Permo; an importer can come later.
- Course prerequisites, grades, refresher reminders by email.
- Competency per work type for people other than the holder.

**Anti-goals** (failure even if it "works")
- An action accepted from someone whose required training was expired, withdrawn or missing at the time of the action.
- A training record that can't be traced to who recorded it, when, and its certificate reference.
- A person recording or withdrawing their own training.
- A withdrawal refused for any reason other than malformed input or an unknown record.
- A site locked out with no way to record training (the site admin and the assessor's own recording right must not depend on records that don't exist yet).

## 3. Constraints

- Pure Rust. New module crate `modules/permo-mod-competency`, following `permo-mod-isolations` and `permo-mod-gas-tests`.
- Every state change is a signed command and an event in the hash-chained log, with recorded effects.
- The engine moves to **0.6.0**; 0.3.0, 0.4.0 and 0.5.0 segments stay `Exact`.
- Backward compatible: packs without courses require nothing, so old sites behave as today.
- Withdrawing training is risk-reducing: never refused by the effects guard.
- Time is the command's `now`; nobody enters a time for the check itself. `passed_on` and `expires_on` are entered dates on the record (they come from a certificate).

## 4. Approaches considered

| | Approach | Trade-off |
|---|---|---|
| **A — chosen** | Training records as their own module; packs map courses to roles and permit types; one shared role check | Records *which* training let someone sign; most work |
| B | An expiry date on the role grant | Cheap; no record of which training, one course per role at most, re-granting blurs "trained" and "allowed" |
| C | Ask an outside HR/learning system at each action | No such system yet; a safety check depending on another system's uptime must fail closed and would block all work when it's down |

The owner picked A (2026-12-06).

## 5. Model

### 5.1 Courses (pack)

```
Course { id, name, valid_for_months: Option<u32> }      // None: no fixed validity; the record's expires_on governs
RoleDef { …, requires: [CourseId] }                     // default empty
PermitTypeDef { …, holder_requires: [CourseId] }        // default empty
```

`facility-maintenance` 0.5.0. *Designer's call:* these periods are typical, are pack data, and a site's competent person should confirm them.

| Course | id | Valid for | Needed by |
|---|---|---|---|
| Gas testing | `gas-testing` | 36 months | role `gas-tester` |
| Isolation authorisation | `isolation-authorisation` | 36 months | role `isolation-authority` |
| Permit issuer authorisation | `permit-issuer` | 24 months | role `issuer` |
| Fire watch | `fire-watch` | 36 months | role `fire-watch` |
| Confined space entry | `confined-space-entry` | 36 months | holder of `confined-space-entry` permits |
| Hot work | `hot-work` | 36 months | holder of `hot-work` permits |

New role `competency-assessor` ("Competency assessor"), which needs no course. Pack validation: course ids unique; every `requires` / `holder_requires` names a defined course; the two new actions need statements.

### 5.2 Training records

```
TrainingRecord { id, actor: ActorId, course: CourseId, passed_on: Date, expires_on: Date,
                 certificate_hash, recorded_by: ActorId, recorded_at: Timestamp,
                 withdrawn: Option<{ by, at, reason_hash }> }
```

| Command | Who signs | Effect |
|---|---|---|
| `RecordTraining { actor, course, passed_on, expires_on?, certificate }` | `competency-assessor` or site admin | New record `TR-<n>`. `expires_on` defaults to `passed_on + valid_for_months`; if given, it may not be later than that. Refused if `passed_on` is in the future, `expires_on <= passed_on`, the course is unknown, the actor is unknown, or the signer is the trainee |
| `WithdrawTraining { record, reason }` | `competency-assessor` or site admin | Marks it withdrawn. Never refused except for malformed input or an unknown record, or the signer being the trainee |

- A course is **current** for a person at time *t* when some record of that course, not withdrawn, has `passed_on <= t < end of expires_on` (the expiry date is the last valid day, in the site's time zone; *designer's call:* UTC if the site has none).
- Several records of one course may exist (renewals); any current one counts.
- Records are never edited or deleted; a mistake is withdrawn and recorded again.
- *Designer's call (builder check), following parent §15.7 (no personal data in the log):* the certificate reference and the withdrawal reason often identify a person, so they live in the erasable actor store; the event carries only their hash. Erasing a person blanks the text and keeps the hash and the record, so the trail stays intact.
- *Designer's call (builder check):* nobody records their own training, with no exception for the admin. A site whose only admin is also its only gas tester grants `competency-assessor` to a second person.

### 5.3 The checks

- **One shared role check** replaces the ad-hoc role tests: `authorised(actor, role, now)` = the actor holds the role at the site **and** every course in `role.requires` is current at `now`.
- **The site admin (owner decision 2026-12-06):** admin-only actions (activating packs, granting and revoking roles, recording and withdrawing training, erasing people) need no training, so a site can never lock itself out. The admin stands in only for the pack roles whose jobs it could always do: `gas-tester` (recording a gas test), `isolation-authority` (the isolation steps) and `area-authority` (closing and reopening an area). When such a role requires courses, the admin needs them current like anyone else, and the recorded signer role is the pack role; a role requiring none the admin reaches as `site-admin`, exactly as before competency. Every other pack role (issuer, fire watch, override authority, requester, …) needs a grant, the admin's included: the admin's training gives it nothing (owner decision 2026-12-06, narrowing decision 4). A stand-in role counts only in those named jobs: it is never added to the admin's usable or held roles, so any other step naming one of those roles (approving or closing a permit, confirming a control, making another permit leave an isolation) needs a real grant. The risk-reducing forms of the named jobs (closing an area, a failed or incomplete gas test, reporting gas) need only `site-admin` held, so the admin can still stop work done in them after a lapse.
- It applies to every risk-increasing role-gated action: permit Request, Approve, Issue, Resume, Handover/AcceptHandover, control confirmations, overrides, isolation commands that start or keep a hold (define, plan, lock, verify, join, remove), passing gas tests, closures' reopening. Refusal names the missing or expired courses: `TrainingNotCurrent { role, courses }`.
- *Designer's call (builder check):* **actions that make the site safer never need training**, so a lapse can never stop someone stopping work: Suspend, Cancel, Reject, Complete, Close; closing an area; leaving an isolation; reporting a lost isolation; reporting gas; a gas test whose outcome is Fail or Incomplete; withdrawing training. "Has a site role" for reports still means any role, current training or not. This keeps SR-GAS-004 and the isolations "never refused" rules intact.
- **Holder checks:** Request, Issue, Resume, AcceptHandover and the emergency override refuse (`HolderTrainingNotCurrent { courses }`) unless the (new) holder has every `holder_requires` course current. *Designer's call:* this is the "expired competency → Red" of the parent spec, applied at the gates, not as a re-check: a holder's lapse does not suspend running work mid-shift, but the permit cannot be issued, resumed or handed back to them.
- *Designer's call (builder check):* the **override** checks the holder's training too, like the gas and isolation rules: an override covers conflicts with other work, not an untrained person in charge of it.
- *Designer's call (builder check):* **replay and recorded apply** check training from the recorded state (training records are part of it), so a log containing an action by someone untrained is refused, whichever instance wrote it. The record that let someone sign is worked out from state when needed (the earliest current record of each required course); it is not copied onto every event.
- **Already-signed actions stand.** A gas test, lock or approval made while the signer was current stays valid when their training later lapses or is withdrawn. *Designer's call:* the training was valid when they acted; invalidating past work would make every lapse a site-wide stop.
- `GrantRole` is unchanged: a role can be granted before training is recorded; it just can't be used until then.
- Pack activation that adds course requirements is allowed; the web app lists the people who would lose the use of a role before an admin confirms.

### 5.4 Floor-wide gas reports (folded in, from the gas tests residual H27 (aa))

Owner decision (2026-12-06): **mark the floor itself.**
- A gas report on a level or the site, recorded while the active gas pack sets `[gas_test] mark_floor = true` (facility-maintenance 0.5.0), marks that space's **own shape** Unsafe as well as every room under it, so open floor and corridors not drawn as rooms are covered.
- Gas tests may now also be recorded for a **level or the site** (not only rooms). The floor-wide marking clears only with a complete passing test of that same space. Each room still needs its own pass. A level with no rooms is cleared by its own test like any other.
- A floor test is evidence only for the floor-wide marking; it is not evidence for permits (they still need a pass of every room they work in).
- Reports recorded under a pack without `mark_floor` (0.4.0 and older, so every 0.5.0-engine segment) replay exactly as they did (rooms only), so 0.5.0 segments stay `Exact`. The behaviour switches on by the active gas pack's `mark_floor`, not by the engine version (ruling C7). A floor already marked stays testable after a downgrade to a pack without it (ruling C8).
- This amends the gas spec §5.2 ("tests are for leaf spaces") for floor tests only. Hazard H27 residual (aa) is closed by this.

## 6. Pack and site changes

- `facility-maintenance` 0.5.0: the courses and requirements above, role `competency-assessor`, statements `record_training` and `withdraw_training`.
- Pack schema: `courses.toml` (optional), `RoleDef.requires`, `PermitTypeDef.holder_requires`.
- Demo seed: a person `cara` (competency assessor); current training for every demo signer; one lapsed record (for example fiona's fire watch expired last month) so the refusal shows.
- Scenarios: one per anti-goal.

## 7. Web app

- **People screen** (sidebar "People", for everyone with a site role; actions for the assessor and admin): each person's roles, their courses with expiry (current / expires within 30 days / expired / withdrawn / missing for a role they hold), and Record training / Withdraw.
- **Refusals** name the course in plain words ("Your gas testing training expired on 3 March"), on the signing dialog and wherever an action button would be (the permit view's `blocked` says why Issue, Resume or Accept handover is missing for training).
- **Me** shows your own training and what expires soon.
- **Pack activation** shows who would lose the use of a role.

## 8. Safety records

- Hazards: H30 an action signed by someone not competent; H31 work held by someone not competent; H32 an untraceable or self-recorded training record.
- Requirements `SR-CMP-001…`, each traced to tests.
- `docs/operations.md`: recording and withdrawing training, renewals, what a lapse does and doesn't stop.

## 9. Owner decisions

1. **Only the people who sign in Permo** are checked (2026-12-06).
2. **Approach A** (2026-12-06).
3. **Floor-wide gas reports mark the floor itself**, cleared only by a passing test of that floor (2026-12-06).
4. **The site admin needs a role's training when doing that role's job**; admin-only actions need none (2026-12-06). Narrowed the same day: the admin stands in only for the roles it always could (gas tester, isolation authority, area authority); every other pack role needs a grant (§5.3).

## 10. Left to the builder

- Exact crate APIs, event and DTO names, error codes, HTTP routes.
- The date type and time-zone handling, within §5.2.
- Where the shared role check lives so every existing role test goes through it.
- Web component structure, within the existing style.
