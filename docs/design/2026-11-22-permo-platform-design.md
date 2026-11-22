# Permo — Permit-to-Work Platform: Design

Date: 2026-11-22
Status: Draft for approval

## 1. Intent

Permo answers one question, in real time and with an auditable reason:

> **"Is it safe for this person to do this kind of work, in this space, during this time window?"**

The answer is **green**, **conditional** (green only if listed controls are in place), or **red** — and every answer carries the reasons that produced it.

The canonical scenario: a gas-leak repair is active in part of a building. Anyone requesting hot work (welding, cutting, grinding) or electrical work in that space — or near enough for sparks or gas to reach — must get red, with "active permit P-104 (gas leak repair) — hot work forbidden within 15 m / same and lower floor" as the reason.

Space is three-dimensional (buildings have floors; sparks fall; gas rises or sinks) and work happens in time windows, so the core problem is **conflict detection between hazard volumes in space × time**, wrapped in the permit-to-work (PTW) discipline used in process plants, construction and facilities.

### Why

This is a **product to sell, open source at its core**. Buyers in safety need to trust the logic that turns a light green, so the decision engine is open. Revenue comes from modules and services around it (see §11).

### Domain grounding (research summary)

The design follows established PTW practice:

- **UK HSE HSG250** (permit-to-work guidance): permit lifecycle, named roles (requester / performing authority, area authority / issuer), signatures at each step, shift handover, suspension, closure with site returned to safe state.
- **SIMOPS** (simultaneous operations, oil & gas): a **conflict matrix** between work/activity types — allowed, allowed with conditions, forbidden.
- **NFPA 51B** (hot work): ~11 m (35 ft) clearance from combustibles; fire watch; sparks travel to lower levels.
- **OSHA 1910.147** (lockout/tagout): isolations held by one job block other work on the isolated system until released.
- **Gas testing**: readings expire; a decision depending on atmosphere must rely on a *fresh* test.

## 2. Goals, non-goals, anti-goals

### Goals

1. A **core + attachable modules** platform, ERP-style (inspired by Axelor): every installation is the core plus the modules it enables.
2. A **decision engine** that combines spatial, temporal and rule-based constraints from all enabled modules into one decision with reasons.
3. **Three target markets** served by industry modules on one engine: process plants, construction sites, operating facilities (hospitals, data centres, factories, campuses).
4. Industry knowledge (work types, conflict matrices, clearances, forms, approval chains) is **versioned data**, editable per customer without a code release.
5. A full **audit trail**: every decision, signature and rule change is recorded with the inputs that produced it.
6. A web UI with a **3D view** of a site showing which spaces are green/conditional/red for a chosen work type and time.

### Non-goals (for now)

- Formal certification of v1 (but see §15.11: certification must remain possible).
- Third-party module authoring / marketplace. Modules are written by the Permo team. The module interface is kept clean so a plugin boundary (data-only modules or WASM) can be added later.
- Native mobile apps (a responsive web UI covers field use initially).
- Proprietary plant 3D formats (PDMS/E3D, SP3D, etc.). Plants start with simple zones; importers come later behind an import interface.
- Replacing a CMMS/ERP. Permo integrates with maintenance systems; it does not schedule maintenance.
- Real-time worker location tracking.

### Anti-goals (failure even if it "works")

- **A false green.** Any missing, stale, unknown or unparseable input yields red (fail-closed). Approximations must over-estimate hazard volumes, never under-estimate.
- **A module overriding another module's red.** Modules can only add restriction.
- **Two conflicting permits approved concurrently** because checks ran in parallel against stale state.
- **Unexplainable decisions.** A red with no reason, or a green that can't be reconstructed later from the audit log.
- Industry-specific concepts leaking into the core.

## 3. Constraints

- Language: **Rust** for all server-side code.
- Rust toolchain is not currently installed on the development machine (`cargo`/`rustc` not on PATH) — first step of the build.
- Safety-critical semantics: correctness and determinism outrank features and performance.
- Open-source core; some modules commercial (license choice: see §12).

## 4. Approaches considered

| Approach | Description | Trade-off |
|---|---|---|
| A. Modular monolith, all code | Cargo workspace; each module a crate implementing a `Module` trait; industry knowledge hard-coded in Rust | Simple, fully compile-checked; every rule tweak needs a release |
| B. Metadata-driven runtime (full Axelor style) | Core interprets module definitions (entities, forms, workflows, rules) from files | Most flexible; means building a low-code platform first, and a custom rule language executing safety logic needs its own heavy verification |
| **C. Hybrid — chosen** | Modules are Rust crates (behaviour compiled and tested); their *content* — work types, matrices, clearances, forms, approval chains — is versioned data loaded and validated by the core | Customers tune rules without a release; safety logic stays in tested Rust; the data format is the natural future boundary for external modules |
| Dropped: microservices per module | Each module its own service | Concurrent approval of overlapping permits is the core failure to prevent; a single serialising decision point is far easier in one process |

**Chosen: C**, by the product owner on the Permo team's recommendation.

## 5. Architecture

```
                        ┌───────────────────────────────┐
  Web UI (TS + three.js)│  permo-server (Axum)          │
  ─── REST + SSE ──────▶│   API routes (core + modules) │
                        ├───────────────────────────────┤
                        │  Module host / registry       │
                        │   ├─ mod-zones                │
                        │   ├─ mod-permits              │
                        │   ├─ mod-conflicts            │
                        │   └─ (later) isolations, gas, │
                        │       ifc, industry modules   │
                        ├───────────────────────────────┤
                        │  Decision engine (core)       │
                        │   spatial-temporal index      │
                        │   constraint combination      │
                        ├───────────────────────────────┤
                        │  Event log + projections      │
                        └──────────────┬────────────────┘
                                       │
                                  PostgreSQL
```

### 5.1 Workspace layout

```
permo/
  crates/
    permo-core/        # domain types, Decision lattice, ids, time, errors — no I/O
    permo-spatial/     # geometry, inflation, spatial-temporal index
    permo-engine/      # decision engine, constraint trait, per-site serialiser
    permo-module/      # Module trait, registry, dependency resolution, pack loading
    permo-store/       # PostgreSQL event log + projections (sqlx)
    permo-server/      # Axum app, auth, wiring, SSE
    permo-cli/         # admin: migrate, load/validate packs, run scenarios
  modules/
    permo-mod-zones/
    permo-mod-permits/
    permo-mod-conflicts/
  packs/
    facility-maintenance/   # first industry pack (launch demo)
    construction/           # WIP
    process-plant/          # WIP
  web/                      # TypeScript + three.js UI
  docs/
```

A build selects modules with Cargo features (`--features mod-permits,mod-conflicts`). At runtime, compiled-in modules can be enabled per tenant/site.

## 6. Core domain model

All types live in `permo-core` unless noted. Industry vocabulary never appears here.

- **Tenant** → **Site** → hierarchical **Spaces** (e.g. building → floor → room/area). Each Site has a local coordinate frame in metres (x, y horizontal, z up) plus optional geo-reference.
- **Space**: id, name, parent, **Geometry**, tags (e.g. `combustible-storage`, `plant-room`), status (open / closed by admin).
- **Geometry** (`permo-spatial`): `Box` (axis-aligned), `Prism` (2D polygon extruded between z-min and z-max — floor plans), `Cylinder` (vertical; point + radius + height), `Sphere`, and `Union` of these. IFC import (later) produces Prisms/meshes reduced to these or to conservative bounding shapes.
- **TimeWindow**: `[start, end)` in UTC; open-ended allowed for indefinite conditions (e.g. a standing area closure).
- **WorkType** (data, from packs): id, name, **hazard tags** it *creates* (e.g. `ignition`, `sparks`, `electrical`, `flammable-atmosphere`) and hazard tags it is *sensitive to*.
- **Hazard**: a tag + an **effect volume rule** (how far the hazard reaches from the work volume): horizontal radius, up/down extent, and propagation flags (e.g. `sparks` extends one floor down; `heavier-than-air gas` extends downward). Defined in packs.
- **Activity**: anything occupying space-time with hazards — an issued permit's work, an isolation, a closed area, a live sensor alarm (later). This is what the engine indexes. Modules create activities; the core does not care where they came from.
- **Actor**: user with roles per site (roles defined in packs, e.g. requester, area authority, issuer, fire watch).
- **Decision** (the central type):

```rust
enum Verdict { Green, Conditional(Vec<Control>), Red }
struct Decision {
    verdict: Verdict,
    reasons: Vec<Reason>,      // every constraint that restricted the result
    evaluated_at: Timestamp,
    inputs: InputSnapshotRef,  // pointer to recorded inputs (pack versions, activities)
}
```

Verdicts form a **lattice**: `Green < Conditional < Red`. Combining two conditionals unions their controls. Combination is commutative, associative and monotone — adding a constraint can never make the result less restrictive.

## 7. Decision engine

### 7.1 The query

```
check(site, actor, work_type, work_volume, time_window) -> Decision
```

Used both for "can I work here?" (read-only) and as the gate inside state transitions (request → approve → issue).

### 7.2 Evaluation

1. **Validate inputs.** Unknown work type → `Red` with reason `UnknownWorkType`; missing geometry, unknown site, inactive pack version → `Red` with reason `InvalidInput`.
2. **Compute effect volumes** of the requested work from its hazard rules (inflate work volume). Approximations must be conservative (superset).
3. **Query the spatial-temporal index** for activities whose effect volumes intersect the request's volume (and vice-versa — the request may be *sensitive* to existing hazards, or *create* hazards that existing activities are sensitive to) and whose time windows overlap.
4. **Ask every enabled module's constraints** for a verdict. Each module receives the request and the candidate activities and returns `Verdict + reasons`. Example: `mod-conflicts` looks up the conflict matrix for each (requested type, existing activity type) pair.
5. **Combine** by lattice join. Any constraint error/panic/timeout → `Red` with reason `ConstraintFailure(module)`.
6. **Record** the decision and its input snapshot to the event log.

### 7.3 Constraint trait (`permo-engine`)

```rust
trait Constraint: Send + Sync {
    fn id(&self) -> ConstraintId;
    fn evaluate(&self, ctx: &EvalContext) -> Result<ConstraintResult, ConstraintError>;
}
```

`EvalContext` is read-only. Constraints cannot see or alter other constraints' results. Only the engine joins results; there is no API for a module to downgrade a verdict.

### 7.4 Concurrency — no conflicting approvals

- Each **site** has a single serialised **decision writer** (one async task owning the site's in-memory index; commands arrive over a channel). Any state-changing transition (approve, issue, extend, re-activate after suspension) is re-checked and committed inside that writer, so two overlapping requests are evaluated one after the other against the latest state.
- Persistence uses a PostgreSQL transaction holding a per-site advisory lock, so multiple server instances remain safe (the lock is the cross-process serialiser; the in-memory writer is the fast path).
- Read-only `check` queries can run concurrently against a snapshot and are labelled advisory; only the committed transition is authoritative.

### 7.5 Time and freshness

- All time is UTC; a `Clock` trait is injected everywhere (tests use a fake clock).
- Inputs with freshness (gas tests, sensor readings, later) carry `valid_until`; expired → treated as missing → red.
- Issued permits whose window ends become **expired** automatically (a scheduler in the site writer); they stop being green for their holders but remain as activities until formally closed (the site is not assumed safe until closure is signed).

## 8. Module system

### 8.1 Module trait (`permo-module`)

```rust
trait Module: Send + Sync {
    fn manifest(&self) -> ModuleManifest;               // id, version, depends_on, pack schema
    fn migrations(&self) -> &[Migration];               // its own tables
    fn constraints(&self, cfg: &PackSet) -> Vec<Box<dyn Constraint>>;
    fn routes(&self) -> axum::Router<AppState>;          // mounted under /api/m/{id}
    fn on_event(&self, ev: &Event, ctx: &ModuleCtx) -> Result<()>;  // react to core events
}
```

- The **registry** resolves the dependency DAG at startup and refuses to start on cycles, missing dependencies or incompatible versions.
- Modules communicate through **core events** (e.g. `PermitIssued`, `ActivityCreated`), not by calling each other's internals, except via declared dependencies.
- Each module owns its tables (prefixed by module id) and its pack section.

### 8.2 Packs (industry content as data)

- A **pack** is a versioned directory of TOML files: work types, hazards and effect rules, conflict matrix, permit forms (field schema), approval chains (which roles sign which transitions), roles.
- Packs are validated by `permo-cli pack validate` and on load: schema check, every referenced id exists, every hazard tag is in the shared vocabulary, and the conflict matrix is complete for all work-type pairs **within the pack**. An incomplete matrix is a validation error and the pack version cannot be activated. See §15.1 for how matrix and hazards combine.
- Pack versions are **immutable once activated**. Customer edits create a new version. Every decision references the pack versions it used. Activating a new version is an audited event requiring an admin role.
- Customers start from a Permo pack and edit; the UI for editing packs is a later module. Initially editing is via files + CLI.

## 9. Initial offering vs work in progress

### Initial offering (v1)

| Part | Contents |
|---|---|
| Core | tenants, sites, spaces, actors/roles, auth, audit/event log, decision engine, module host, pack loading, REST API, SSE live status |
| `mod-zones` | define spaces with Box/Prism/Cylinder geometry, area closures |
| `mod-permits` | permit types from packs, lifecycle state machine, signatures, handover, suspension, closure |
| `mod-conflicts` | conflict matrix + hazard effect volumes as a constraint |
| Pack `facility-maintenance` | hot work, electrical, confined space, working at height, gas line work, general; matrix; clearances |
| Web UI | site 3D view (zones coloured by verdict for a selected work type + time), permit list/forms/signing, "check here" screen usable on a phone |
| CLI | migrate, pack validate/activate, run scenario files |

### Work in progress (attach later, roughly in this order)

1. `mod-isolations` (lockout/tagout points, isolation certificates linked to permits)
2. `mod-gas-tests` (manual readings with expiry; later live sensor feeds)
3. `mod-ifc` (IFC import → spaces)
4. Packs `construction` and `process-plant`
5. Pack editor UI, reporting/exports, SSO
6. Plant-model importers, external module boundary (data-only / WASM)

### Permit lifecycle (`mod-permits`)

```
Draft ─request─▶ Requested ─approve─▶ Approved ─issue─▶ Active
  │                 │ reject              │ cancel        │  ▲
  ▼                 ▼                     ▼        suspend│  │resume (re-check)
Cancelled        Rejected             Cancelled           ▼  │
                                                       Suspended
Active ─work complete─▶ AwaitingClose ─close (area authority)─▶ Closed
Active/Suspended ─window ends─▶ Expired ─close─▶ Closed
```

- `approve`, `issue`, `resume`, `extend` are gated by the engine (committed inside the site writer).
- Each transition requires the signatures defined by the pack's approval chain; a signature is an audited event (actor, role, timestamp, statement text version).
- **Handover**: the performing authority role can be transferred between actors with both signatures; the permit stays active.
- A permit's activity (its hazard volume in the index) exists from `Approved` until `Closed` — approved-but-not-yet-issued work already reserves its space-time.

## 10. Storage, API, audit

- **PostgreSQL** via `sqlx`. Append-only `events` table is the source of truth for safety-relevant state; projections (permits, activities, spaces) are rebuilt from it. Module-owned plain tables are allowed for non-safety data.
- **Tamper evidence**: each event stores the hash of the previous event per site (hash chain). Verification via CLI. Events record command inputs and outputs, and replay must reproduce the recorded outputs exactly.
- **API**: REST/JSON under `/api` (core) and `/api/m/{module}`; OpenAPI generated (e.g. `utoipa`). **SSE** stream per site for live verdict/permit changes.
- **Auth**: local accounts + API tokens in v1; roles per site from packs. SSO (OIDC) is a later module.

## 11. Web UI

- TypeScript + three.js (chosen because mature IFC tooling — e.g. web-ifc — is JavaScript).
- v1 screens: site 3D view with work-type + time selector and coloured spaces; click a space → decision with reasons; permit list, form, signing flow; phone-friendly "check here" screen (pick space, pick work type → verdict + reasons).
- The UI never computes verdicts; it only displays the server's decisions.

## 12. Open source and commercial split

- **Open**: all core crates, `mod-zones`, `mod-permits`, `mod-conflicts`, CLI, web UI base, one or more starter packs.
- **Commercial** (candidates): hosted service, industry packs maintained to standards, IFC/plant importers, SSO, advanced reporting/exports, support.
- License: **undecided** — see open questions.

## 13. Testing strategy

- **Unit tests** per crate; domain crates (`core`, `spatial`, `engine`) have no I/O and are tested without a database.
- **Property tests** (`proptest`):
  - lattice join is commutative, associative, monotone;
  - adding any activity or constraint never turns Red/Conditional into Green;
  - geometry inflation always contains the exact effect region (over-approximation);
  - intersection is symmetric.
- **Scenario tests**: TOML scenario files (site + pack + sequence of actions + expected verdicts), runnable via `permo-cli scenario run`, covering the canonical cases (gas leak + hot work above/below/beyond radius; two concurrent approvals; expired permit; suspended permit resumed after a conflicting permit appeared; missing matrix entry).
- **Concurrency tests**: many parallel overlapping approve requests → at most one compatible set committed.
- **Fault injection**: constraint error/panic → red.

## 14. Decided vs left to the builder

**Decided:** Rust server; approach C; core/module/pack split as above; fail-closed semantics; lattice combination; per-site serialised writer + advisory lock; PostgreSQL event log; Axum; TypeScript + three.js UI; v1 scope in §9; launch demo on the facility-maintenance pack.

**Decided after builder review:** see §15 (each marked as the designer's call unless noted).

**Left to the builder:** exact crate APIs and naming; choice of geometry/intersection library (`parry3d`, own implementation, `rstar` for indexing) provided over-approximation holds; TOML schema details for packs and scenarios; UI framework around three.js; migration tooling; how expired-but-unclosed permits are surfaced in UI.

## 15. Rules settled after builder review

Each item below is the **designer's call** unless marked otherwise; the product owner can override any of them.

### 15.1 How conflicts are detected — hazards first, matrix on top
- **Hazards are the base mechanism**, evaluated by `mod-conflicts` using the engine's spatial-temporal query: if any activity's *created* hazard effect volume intersects a volume whose activity is *sensitive* to that hazard (either direction), the result is at least the hazard's configured verdict (default Red).
- **The conflict matrix is an overlay** keyed by (work type, work type). It can only add restriction (Forbidden, or Conditional with controls) — joined by the lattice. It cannot relax a hazard conflict.
- Activities without a work type (area closures, isolations, sensor alarms) take part **through hazard tags only**. An area closure is an activity creating the hazard `area-closed` to which every work type is sensitive.
- **Shared hazard vocabulary**: hazard tags come from one core-distributed vocabulary file (`ignition`, `sparks`, `flammable-atmosphere`, `electrical`, `toxic-atmosphere`, `falling-objects`, `area-closed`, …), extensible by packs with namespaced tags. This is what makes conflicts across packs work (§15.6).

### 15.2 Conditional verdicts and controls
- Controls are **typed data**: `Control { id, kind, params, evidence_required, valid_for }`, kinds defined in packs (e.g. `fire-watch`, `gas-test`, `isolation-confirmed`, `barrier-erected`, `combustibles-removed`).
- `approve` may proceed on Conditional; the controls are attached to the permit.
- `issue` and `resume` require every attached control to be **confirmed** by evidence: a signature by the role named in the pack, and for some kinds a linked record (gas test, isolation certificate). Missing or expired evidence → Red at the gate.
- Controls with `valid_for` (e.g. gas test 2 h) expire; an expired control on an active permit triggers §15.4.

### 15.3 Hazard reach — conservative metric, floors from the space hierarchy
- Effect volumes are metric inflation (horizontal radius, up/down extents) of the work volume.
- "N floors down/up" in a hazard rule resolves via the Space hierarchy: spaces marked as `level` define z-ranges; "one floor down" extends the volume to the bottom of the level below.
- **v1 ignores barriers** (walls, slabs, fire compartments never reduce reach). This over-reports conflicts but cannot under-report. A later `mod-compartments` may let an authorised engineer declare barriers and vertical connections (shafts, stairwells) — with barriers reducing reach only via an audited, signed declaration.

### 15.4 Change after approval — automatic re-check, system suspension
- On every safety-relevant event (new activity, closure, control expiry, pack activation, sensor alarm later), the site writer **re-checks every Approved/Active/Suspended permit** whose volume or effect volume is touched.
- If an **Active** permit's verdict worsens to Red, it moves to **Suspended (system)** with the reason, and the area authority and permit holder are notified (SSE + notification hook). Resuming requires a passing re-check plus the normal resume signatures.
- If an **Approved** (not yet issued) permit becomes Red, it is flagged `blocked`; `issue` will fail until it clears.
- **Pack versions**: a permit keeps the pack version it was approved under for its forms and approval chain, but re-checks evaluate conflicts against the **currently active** pack (new safety rules apply immediately). Activating a pack version triggers a site-wide re-check.
- The SSE "live verdict" stream carries these re-check outcomes.

### 15.5 Actor in `check`
- v1: role and permission checks only (is this actor allowed to request/perform/sign for this permit type at this site).
- Competency/training with expiry is a WIP module (`mod-competency`), added to the §9 WIP list after isolations and gas tests. When enabled, expired competency → Red.

### 15.6 Pack scope
- Packs are activated **per site**; a site can run **several packs at once** (e.g. construction work inside an operating hospital).
- Work type ids are namespaced by pack (`construction/hot-work`).
- The matrix is required complete only within a pack; work types from different packs interact through the shared hazard vocabulary (§15.1), optionally refined by a **site-level cross-pack matrix** that can only add restriction.
- Every decision records the set of `(pack id, version)` it used.
- *Decision 2026-11-23 (ruling S21, residual):* signature statements (§15.7) are looked up per action across all active packs, not per pack, so packs activated together must define identical text for every statement they share; every pack must define an `activate_packs` statement (ruling S22). Independently written packs with differing statement texts therefore cannot be combined on one site until a per-pack statement lookup is designed (later plan).

### 15.7 Personal data
- Events reference actors by **opaque ids**; names, contact details and signature images live in a separate `actors` store that can be erased or anonymised without breaking the hash chain. Signature events store a hash of the signed statement text and the actor id.
- Retention periods are configurable per tenant; the default keeps safety events indefinitely.

### 15.8 What gets recorded
- Recorded with full input snapshot: every gated transition and its decision, every re-check outcome (§15.4), and every explicit single-space `check` made from the "check here" screen or the API (what a worker acted on).
- Not recorded individually: bulk advisory checks for colouring the 3D view. The view request is logged (who, site, work type, time) without per-space snapshots.

### 15.9 Emergency override (product owner decision: overrides allowed)
- Only a **human** holding the pack-defined `override-authority` role at the site can override a Red; modules never can (the §2 anti-goal still holds for modules).
- An override requires: a reason (free text + reason category), **re-authentication** at signing, and a time limit (max duration set in the pack). It does **not** change the verdict: the Decision stays Red and gains `override: Some(Override { by, reason, category, signed_at, expires_at })`. Everywhere it is shown as "Red — overridden by X because Y".
- The overridden permit enters `Active (overridden)`. Every other active permit in conflict with it is moved to **Suspended (system)** immediately (§15.4), with the override as the reason, and their holders and area authorities are notified.
- When the override expires, the permit is re-checked; if still Red it becomes Suspended (system).
  - *Decision 2026-11-23 (ruling S11, supersedes the line above):* on expiry the permit is re-checked and returns to the gate it was overridden from, never plain Active: overridden from Requested → Requested (its activity removed); from Approved → Approved (blocked if still Red; still needs Issue); from Suspended → Suspended (system), reason "override expired…" (still needs Resume). After an emergency the normal approval chain must be completed before work continues. An override from Requested is not an approval (ruling S18): if the permit is suspended while overridden, an area authority must approve it before it can be resumed.
- Overrides are a distinct audited event type and appear in a dedicated report.

### 15.10 Deployment (product owner decision: both hosted and self-hosted)
- One codebase, one server binary (plus the static web UI).
- **Tenant = one PostgreSQL database.** Self-hosted installs run a single tenant; the hosted service runs one database per customer, with a small control-plane database mapping tenants to databases. No tenant data ever shares a database.
- Multiple server instances are supported in both modes; per-site serialisation relies on the per-site advisory lock (§7.4), and a site's writer runs on whichever instance holds that lock.
- Shipping: container image and a plain binary; configuration via file + environment variables.

### 15.11 Certification readiness (product owner decision: make certification possible)
v1 makes no formal certification claim, but is built so that IEC 61508 / IEC 61511-style assessment, ISO 45001 evidence and 21 CFR Part 11-style electronic-signature review are possible without rework:
- **Safety requirements** live in `docs/safety/requirements.md` with stable ids (e.g. `SR-ENG-003`); every requirement is traced to tests (test names or attributes reference the id) and a CI report lists untested requirements.
- **Hazard log** for Permo itself (`docs/safety/hazard-log.md`): software failure modes (false green, lost event, clock skew, …) with mitigations mapped to requirements.
- **Code rules**: `#![forbid(unsafe_code)]` in core, spatial, engine and module crates; no panics in decision paths (clippy `unwrap_used`/`expect_used`/`panic` denied there); pinned toolchain (`rust-toolchain.toml`) and MSRV.
- **Dependencies**: `cargo-deny` (licences, advisories, bans) and `cargo-vet` or equivalent audit records in CI; minimal dependency set in decision-path crates; `Cargo.lock` committed.
- **Verification evidence**: coverage reports for domain crates, property + scenario test results archived per release, reproducible release builds with recorded hashes.
- **Electronic signatures**: each signature records actor id, role, meaning (statement text version and hash), timestamp from the server clock, and requires re-authentication; signatures are bound to the record they sign via the hash chain.
- **Change control**: pack activation, module enablement and configuration changes are audited events with the approving actor.
