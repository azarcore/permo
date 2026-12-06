# Permo in-app help: guide and FAQ — design

Date: 2026-12-06. Status: draft for owner approval.

## 1. Intent

People using Permo on site — requesters, area authorities, issuers, fire watches, gas testers, isolation authorities, competency assessors, override authorities, site admins — get stuck at the same few moments: a permit is red, a button is missing, a step is refused, training has expired, a floor is marked unsafe. Today the app says *what* happened (the outcome and reason lines) but has no help: no guide to how the app is used and no place that answers "why can't I…?" and "what do I do now?".

The owner wants (a) an **app guide** — how Permo is used, job by job — and (b) an **FAQ that answers people's questions**, inside the web app, for the people using it on site, phones included.

Owner decisions (2026-12-06):
1. **Version 2: help that knows the situation.** A written, searchable guide and FAQ, plus "Why?" help at the exact place someone is stuck, filled in with the facts of that case. No AI assistant (data must not leave the site; a confident wrong answer about safety is unacceptable). An assistant may be added on top later.
2. **Permo's own text only, filled in from the site's packs.** No site-written notes yet; leave room to add them later.
3. **Approach A:** the articles ship inside the web app; no server, API, event-log, pack or golden-log change.

## 2. Goals

- A **Help** area (`/help`, `/help/:article`) with the guide and the FAQ, reachable from the sidebar / phone sheet on every screen, usable signed in at any site.
- **Search** by plain words ("cant issue", "expired", "red", "gas") that finds the right article through synonyms ("issue" ↔ "start work", "lapsed" ↔ "expired"), instant, on the phone, no network.
- **"Why?" where people get stuck:** every refusal outcome, every blocked-step line on a permit, every red/amber reason line on a verdict, and the Check here verdict offers a "Why?" link that opens the matching answer in a sheet over the current screen, with the case's own facts on top (the lines the app already computes — e.g. "Alice's Hot work training expired on 3 Dec") and the general answer below: what it means, who can fix it, what to do next.
- **Per-screen help:** each screen's header has a small help link to that screen's guide article.
- **Names match the site:** role names, course names, work-type names, control names and hazard words come from the data the app already loads (catalog, people, me), so a site with a different pack reads its own names.
- **Complete coverage, enforced:** every error name the server can record and every reason-code family has an answer; a missing one fails the web test suite.

## 3. Non-goals

- AI or free-text question answering; anything sent to an outside service.
- Site-written notes or an editor (later step; §9).
- Server or API changes, new endpoints, schema regeneration, pack-format changes.
- Translations (the app is English-only today; articles live where copy can later be translated alongside `copy.ts`).
- Videos, interactive tours, onboarding wizards.
- Help for people who run the system (deploy, backups, packs on the CLI): that stays in `docs/operations.md`.

## 4. Anti-goals (failure even if it "works")

- **Help that suggests a way around a safety check.** Answers say who can fix the cause (record a renewal, pass a gas test, remove the isolation, ask for a grant); they never suggest an override for something an override cannot cover (unsafe air, training), never suggest retrying a refused risk-increasing step under someone else's name, and the override article states its limits plainly.
- **Help that contradicts the app.** An answer must never claim a step is possible when the server would refuse it. The case facts come from the server's own outcome/reasons; the general text describes the rule, not a promise.
- **Help that goes stale silently.** A new error name or reason code without an answer must fail the tests.
- **Help that gets in the way.** No pop-ups, no auto-opening, no blocking the safety colours or verdict. Help is always one tap away, never in front.

## 5. Constraints

- Web stack as today: React 19, react-router 7, TanStack Query, Tailwind + shadcn/ui (Radix), lucide icons, vitest + Testing Library, Playwright e2e with axe. No new runtime dependency unless the builder shows it is needed (a markdown parser or search library is not needed; see §7.2).
- Copy rules as the rest of the app (`copy.ts`, `docs/web-ui.md`): plain words, sentence case, active voice, names by what people understand, no jargon, no internal ids except permit/space/system ids the user already sees.
- The safety-colour guard (`theme.guard.test.ts`) applies: help never uses verdict colours decoratively.
- Accessibility: keyboard reachable, visible focus, the sheet is a proper dialog, axe-clean; works at 375 px.
- Works signed in at any site; Help needs no role (a person with no role can still read how to get one).
- The demo password is never printed in help or tests.

## 6. Approaches considered

| | Approach | Trade-off |
|---|---|---|
| **A — chosen** | Articles ship inside the web app as typed content; search runs on the device; "Why?" keyed by the reason/error codes the server already sends; names from data already loaded | No server change; instant and offline; tested with the web suite. Site notes later need storage (then move to B for that part) |
| B | Server serves the help through a new API | Easier site notes later and reusable by other clients, but an API, server tests and schema change now for no gain while all text is Permo's |
| C | Help text carried in each rule pack | Pack-specific help, but changes the pack format and its strict versioning, and every pack must carry a full guide |

## 7. Design

### 7.1 Content

Articles are typed content modules in `web/src/help/` (builder's call on exact file layout). Each article has: `id` (stable slug, used in URLs and links), `kind` (`guide` | `faq`), `title`, `summary` (one line, shown in lists and search), `keywords` (extra search words/synonyms), `audience` (the roles whose work it is, or everyone), `screens` (routes it is the help for), and a `body` made of simple blocks: paragraphs, numbered steps (only for real sequences), "who can do this" lines, notes, and links to other articles or screens. Text that names site data is a function of a `HelpContext` (catalog, people/me, the case facts) so names are the site's own; a missing name falls back to a plain generic word ("the required course").

**Guide articles** (one per job, in plain steps), at least:
- Getting around: sites, the overview, the map and its colours, the phone layout.
- Your roles and training (the Me screen; usable vs held roles; what expiring training means).
- Requesting a permit (work type, where and when, volume picker, controls).
- Approving, issuing and activating; signing (what a signature means, re-entering the password).
- Running work: suspend, resume, handover and accept handover, complete, close, cancel, reject.
- Check here on a phone (what green/amber/red mean where you stand; "clear until").
- Areas: closing and reopening.
- Isolations: systems, plans, lock, verify, join, leave, remove, lost isolations.
- Gas tests: recording a test, reporting gas, unsafe spaces and floors, how a space is cleared.
- Training and People: recording and withdrawing training (assessors), what others can see.
- Emergency override: when it is allowed, what it never covers (unsafe air, training, …), the overrides report.

**FAQ articles**, at least one per stuck moment:
- Why is my permit / this space red (or amber)? — one answer per reason family: conflict with other work (hazard), conflict matrix forbids/conditional, closed area, missing control, expired control, system locked out, unsafe air, invalid input / no level data / unknown work type or hazard.
- Why can't I do this step? — one per error name: Forbidden (no role), TrainingNotCurrent, HolderTrainingNotCurrent, InvalidTransition, Blocked, ControlsNotConfirmed, IsolationNotVerified, JoinedToLostIsolation, SystemLockedOut, GasEvidenceMissing, AtmosphereUnsafe, InvalidOverride, ReauthenticationStale, SignatureRequired, SelfRecording, and every other error name the server can record (the full list is the coverage source, §7.5).
- Why is a button missing? (blocked steps; roles; state).
- My training expired — what can I still do? (stopping work never needs training).
- What does an unsafe floor marking mean, and why is my room red when its own test passed?
- Who can fix this? (role-by-role "who does what").
- I have no role at this site.

Content accuracy: every rule stated in an article must match the behaviour in the specs and safety requirements (`docs/design/*`, `docs/safety/requirements.md`). The builder records, as a comment in each article, the SR ids or spec sections it restates, so a later rule change can find the help that describes it.

### 7.2 Search

Client-side, no dependency: normalise (lower-case, strip punctuation, collapse "can't"→"cant"), tokenise, expand with a small synonym table (issue/start, lapsed/expired, red/blocked/stopped, gas/air/atmosphere, lock/isolation, …), score title > keywords > summary > body, prefix matching for partial words. Empty results show the most-used articles and a line on where to ask (a site admin). The index is built once from the article list at load.

### 7.3 Where help appears

- **Help screen** `/help`: search box at top; below it, "Your jobs" (guide articles whose audience matches the signed-in person's held roles at this site) first, then all guide articles grouped by job, then the FAQ. `/help/:article` shows one article with links to related ones. Sidebar and phone sheet get a Help item for everyone.
- **Per-screen help link** in each screen's `PageHeader` (a small "Help" link, not a floating button), going to the article whose `screens` names that route.
- **"Why?" links**, opening a help sheet (Radix dialog / bottom sheet on a phone) over the current screen:
  - on every refusal shown by `Outcome` / `explain()` — keyed by the error name;
  - on each blocked-step line on a permit (`PermitView.blocked`) and the override-blocked line;
  - on each reason line of a verdict (`phraseReasons`) and on the Check here verdict — keyed by the reason-code family (`hazard:`, `atmosphere-unsafe:`, `constraint-failure:`, control missing/expired, area closed, system locked out, input errors).
  The sheet shows the case facts first (the explanation lines the screen already computed — names, dates, courses, roles, spaces — passed in, never re-derived), then the article body, then "Open in Help" for the full page. The sheet's URL state is not required; the full article has its own URL.

### 7.4 Filled in from the site

`HelpContext` is built from queries the app already makes (catalog: work types, roles, controls, courses; people/me: the person's roles and training) through existing TanStack Query hooks — no new requests. Role and course names use the existing label helpers (`roleLabel` etc.). While data is loading or unreadable, articles render with generic words, never blank or broken.

### 7.5 Coverage and tests

- A coverage test fails if any error name the server can record, or any reason-code family the web knows, has no FAQ answer. Source of the error-name list: the builder's call — preferably a check that compares the web's list against the Rust `permo_events::error_name` variants (e.g. a small script in `scripts/check.sh` or a Rust test that writes/compares a list), so a new server error fails CI. This must not change any recorded log or golden.
- Vitest: search ranking and synonyms; placeholders fill from a fake catalog and fall back cleanly; "Your jobs" ordering by held roles; each screen's header help link resolves to an article; the Why? sheet shows the case facts then the answer; article links all resolve (no dead `id`s).
- A content lint test: no article mentions a bypass pattern (e.g. suggests an override in an article whose subject an override cannot cover — unsafe air, training); every article has title, summary and at least one keyword.
- Playwright e2e (demo seed): fiona's refused fire-watch confirm → Why? → the training answer naming the expired course; Help search "unsafe floor" finds the gas article; `/help` and the sheet are axe-clean on desktop and phone width.

### 7.6 Docs

`docs/web-ui.md` gains a "Help" section (where help lives, how to add an article, the coverage rule). No safety requirement changes: help adds no safety behaviour; it must only restate it.

## 7.7 Settled after the builder check (designer's calls)

1. **Error-name coverage source:** the union of every name `permo_events::error_name` can emit and every error name the server or recorder can return outside it (today at least SignatureRequired, ReauthenticationStale, StatementMismatch, LastAdmin, InvalidPack — the builder finds their Rust source and lists them in one place). The sync check compares the web's answer table against that union.
2. **Reason-code families** come from the Rust `ReasonCode` enum (`crates/permo-core/src/decision.rs`): one family per variant (InvalidInput, UnknownWorkType, UnknownHazard, NoLevelData, HazardConflict, MatrixForbidden, MatrixConditional, AreaClosed, ConstraintFailure, ControlMissing, ControlExpired, SystemLockedOut, AtmosphereUnsafe). `phrases.ts` is refactored to export a single family table and a `familyOf(reason)` function; the coverage test uses it.
3. **Keys travel with the lines:** `explain()`, `phraseReasons()` and the blocked-step renderer may change shape so each phrased line carries its help key (e.g. `{ text, helpKey }`). Never parse keys out of text.
4. **Unknown or unanswered code at runtime:** the Why? link is always shown; it opens a safe generic answer ("Permo refused this step. The lines above say why. A site admin can explain the rule that applies.") with no workaround suggested.
5. **Audience:** articles name stable role ids of the shipped pack (`requester`, `area-authority`, `issuer`, `fire-watch`, `gas-tester`, `isolation-authority`, `competency-assessor`, `override-authority`, `site-admin`). "Your jobs" uses *held* roles, lapsed training included (the person still does that job and needs to know what they can still do). If none of the person's roles match any article (a pack with other role ids), "Your jobs" is hidden and every article is listed.
6. **Safety accuracy:** `docs/safety/requirements.md` and the specs are the authority. Each article cites the SR ids / spec sections it restates (§7.1); the per-task review and the final review check every article against its citations. Help adds no safety requirement.
7. **Screen mapping:** every screen with a `PageHeader` has a help article (the site picker uses "Getting around"; permit detail uses the running-work article); a screen without one fails the tests.

## 8. Builder's calls (left open)

- Exact file layout and article data shape beyond §7.1; component names.
- Synonym table contents; scoring weights.
- Sheet vs drawer component from the existing shadcn/Radix set.
- How the error-name coverage list is kept in sync (§7.5), within "no server behaviour change".
- Article wording, within §4–§5 and §7.1 accuracy rule.

## 9. Later (not in this design)

- Site-written notes (on-call numbers, local rules), shown under the matching article, edited by site admins — likely a small server store (approach B for that part).
- An optional AI assistant answering from these articles and live state, off by default, never for self-hosted sites without consent.
- Translations.
