# Permo Web UI — Design

**Status:** draft for approval · **Date:** 2026-11-22 · **Parent spec:** `2026-11-22-permo-platform-design.md` §11

## 1. Intent

The owner wants to *see the tool*: the server, engine and safety workflow are built (Plans 1–3b) but nothing shows them. This is the first real version of the product's web app (not a throwaway), the one a site crew, an area authority and a buyer in a demo would use. It must make the core promise visible: **which spaces are safe for which work, right now, and why** — and let people run the permit workflow (request → approve → issue, signing, handover, override) end to end against the real server.

Success: on the demo building, someone opens the app, picks "hot work", sees the plant room red because gas-line work is active, clicks it and reads why; then walks a permit through its life, signing each step, and watches a second window update live without refreshing.

## 2. Goals

- The v1 screens from parent spec §11, plus the Plan 3b workflow:
  1. **Sign in** (username + password → token).
  2. **Site picker** (sites the user is a member of, with their roles).
  3. **Site 3D view**: spaces drawn from the site model, coloured green / conditional / red for a chosen work type and time; click a space → the server's decision with reasons and required controls. Level filter (show one floor / all). Active permits and closed areas drawn as volumes.
  4. **Permits**: live list with state; permit detail (window, volume, holder, controls, last decision, override, pending handover, history from events); create-permit form (type, holder, volume picked from a space or drawn as a box, window).
  5. **Signing flow** for every signed action: show the statement text → ask for the password → get a signing ticket → send the action with the statement hash → show the recorded outcome (including recorded refusals).
  6. **Transitions** the user's roles allow, shown as actions on the permit; refused ones explained using the server's outcome (never pre-judged as authoritative by the UI).
  7. **Handover** (offer, accept, withdraw) and **emergency override** (reason, category, duration; prominent "emergency" styling; countdown to expiry).
  8. **Overrides report** (site-admin / area-authority).
  9. **"Check here"** — phone-first screen: pick a space (list or map tap), pick a work type → verdict + reasons, recorded as a check.
  10. **Live**: every screen updates from the site event stream; a second window reflects changes within ~1 s.
  11. **Close / reopen an area** (site-admin / area-authority): label, volume (pick a space or numeric box), window — the demo's "evacuate the plant room → everything there turns red" moment. *(Builder's-check call: added because it is a core safety action and the 3D view already draws closed areas.)*
  12. **Confirm a control** (e.g. fire watch, gas test) on a permit whose decision is conditional, by a holder of the matching role. *(Call: needed so "conditional" can be completed in the UI.)*
- Works on desktop and phone (responsive; "check here" designed for phone first).
- Accessible: verdict always shown as colour **and** label/icon (colour-blind safe), keyboard usable, readable contrast; WCAG 2.1 AA as the target.

## 3. Non-goals (v1)

- Pack editor, site creation/editing, role management, pack activation UI (CLI/API stay the way; role grant may come later).
- IFC/BIM import (site model TOML only; three.js leaves the door open).
- Offline mode, native apps, push notifications, SSO, i18n beyond English (strings kept in one place so translation can come later).
- Multi-site dashboards and reporting/exports.

## 4. Anti-goals (failure even if it "works")

- **Showing green when the UI doesn't know.** If the live feed is down, data is stale, or a request failed, the UI must say so loudly and never show stale colours as current. Unknown = grey with "not current", never green.
- **The UI deciding safety.** It never computes or infers verdicts, permissions or outcomes; it displays the server's. Hiding buttons by role is a convenience only — the server's recorded outcome is the truth and is always shown.
- **Signing without reading.** The statement text is shown in full before the password prompt; the hash sent is the one of the text displayed.
- **Leaking secrets.** Passwords are never stored or logged; the token lives in memory + `sessionStorage` (not `localStorage`), cleared on sign-out; nothing secret in URLs.
- A heavy app that is slow to open on a site phone. Budget: "check here" usable within ~2 s on a mid-range phone over 4G; 3D code loaded only when the 3D view opens.

## 5. Constraints

- Parent spec: TypeScript + three.js; UI never computes verdicts; one server binary plus the static web UI; hosted and self-hosted; open-core (web UI base is open).
- Server facts (today):
  - Auth: `POST /api/auth/token` → bearer token; `whoami`; non-members get 404.
  - Commands answer `201 {seq, event}`; a refusal is a *recorded* outcome inside a 201, not an HTTP error.
  - Signed actions need `signing_ticket` (from `POST /api/auth/signing-ticket {password}`, single use, 120 s) and `statement_hash` (from `GET /statements`).
  - Live feed: `GET /stream?from=<seq>` (SSE framing, bearer header; resume via `from`, not `Last-Event-ID`), control frames `resync`, `unavailable`, `revoked`; keep-alive 15 s. Browser `EventSource` can't send the header → use `fetch` streaming.
  - `verdict-map?work_type&start[&end]` gives every space's decision (advisory, not recorded); `POST /checks` records a check.
- Node 20 + pnpm are available on the dev machine.

## 6. Approaches considered

1. **React + react-three-fiber (chosen by the owner).** One component model for 3D, forms, lists, dialogs and live updates; mainstream, easy to hire for and to extend per module/pack. Cost: larger dependency tree.
2. Plain TypeScript + three.js + small web components. Fewest dependencies; but hand-built state, forms and live wiring that grows with every module.
3. Server-rendered (htmx) + a three.js island. Less JS; fights the live, interactive parts (signing dialogs, live colouring, phone check).
4. Bevy (Rust → WASM), raised by the owner. Rejected for v1: multi-MB WASM on site phones, game-oriented UI weak at forms/text input/accessibility, thin IFC tooling in Rust, frequent breaking releases (costly for certification evidence). Possible later as an optional high-end viewer.

## 7. Design decisions

### 7.1 Stack (builder may substitute equivalents, keeping the intent)
- Vite + React + TypeScript (strict); react-three-fiber + drei for the 3D view; TanStack Query for server state; React Router; a headless accessible component library (e.g. Radix) with our own styling; Vitest + Testing Library; Playwright for end-to-end against a real server.
- Lives in `web/` at the repo root; `pnpm` workspace; lockfile committed.

### 7.2 Server additions (small, in Rust, part of this project)
The UI needs data the API doesn't expose yet. Each is read-only, member-only (404 otherwise), documented in OpenAPI, tested:
- **`GET /api/sites/{site}/model`** → the site's spaces with id, name, parent, `level` flag and shape (the existing Shape JSON: box / prism / cylinder / sphere / union, metres, z up). Derived from the recorded site model.
- **`GET /api/sites/{site}/catalog`** → from the active packs: work types (id, name), permit types (id, name, work_type, max duration, which roles may do each transition), control kinds, override categories and max duration. Lets the UI build forms and role-aware buttons without hard-coding pack content.
- **`GET /api/sites/{site}/members`** → actors at the site with display name and roles (for holder / handover pickers and to show names instead of opaque ids). Names come from the store, never from events (events keep only opaque ids).
- **`GET /api/sites/{site}/areas`** → currently closed areas `[{area, label, volume, window}]` (who closed it is in the event history) (members). The UI never rebuilds state from events.
- **`PermitView.allowed_transitions`** → for the calling actor, the transitions that are valid from the permit's current state *and* that the caller's roles may perform per the active packs (e.g. `["approve","reject"]`). Computed by the server from the same rules the engine applies; the UI shows exactly these as buttons. Still advisory: the engine re-decides on execution and the recorded outcome is shown. Similarly `PermitView.can_override: bool` and `can_confirm: [control kinds]`.
- **Static serving**: config `web_root` (optional path). When set, the server serves the built UI at `/` with an SPA fallback for non-`/api` paths, correct caching (hashed assets long-cache, `index.html` no-cache) and a strict Content-Security-Policy. Same origin → no CORS needed. Unset → API only, as today.
- Development uses the Vite dev server proxying `/api` to a local `permo serve`.

### 7.3 Live data
- One stream connection per open site (shared across screens), via `fetch` streaming with the bearer header; tracks last seq; reconnects with backoff using `from=last_seq`; on `resync` reloads state; on `revoked` signs out of the site with a message; on `unavailable` shows the site as unavailable.
- Events invalidate the relevant queries (permits, verdict map, overrides) — the UI re-fetches the server's view rather than applying events itself (keeps "UI never decides").
- A visible **live indicator**. When not live for >~20 s (missed keep-alives) or on error, all verdict colours turn grey "not current" until fresh data arrives.

### 7.3a Resolved details (from the builder check)
- **Signed vs unsigned** (fixed by the server): every permit transition — including `handover`, `accept_handover`, `withdraw_handover`, `suspend`, `resume` — plus confirm control, override and pack activation are signed (statement + password). Unsigned: sign in, create permit, record a check, close/reopen area, grant/revoke role, all reads.
- **Paths**: the stream is `GET /api/sites/{site}/stream?from=<seq>`; all site routes are under `/api/sites/{site}/…`.
- **Time and ticks**: the stream carries `ticked` events (with `changed` permit ids) at the server's tick interval. When the time selector is "now", the verdict map re-queries on every `ticked` event and at least every 60 s; a selected future/past time re-queries only on relevant events (permit, area, pack changes).
- **Staleness**: on `resync`, `unavailable`, a dropped connection, or >20 s without any frame (keep-alives are every 15 s), all verdicts render grey "not current" and the permit list shows a "not live" banner until the refetch after reconnect succeeds.
- **Recorded outcomes**: a 201 whose `event.outcome` is `error` is a normal result shown as a refusal with plain-language reasons (not an exception); transport errors (4xx/5xx, network) are shown as errors with retry.
- **Tokens** do not expire on their own (they end on sign-out, revocation, disabled account). Any 401 outside the signing flow → back to sign-in with a message, returning to the same screen afterwards; unsaved form input is not preserved (v1). On sign-out the client discards the token (server-side token revocation on sign-out if a revoke-own-token endpoint is cheap to add; otherwise documented).
- **Check here** sends the selected space's shape from `/model` as the check volume, window = now; shows the recorded decision; the `check_recorded` event appears on the feed. `/model` and `/catalog` are cached by the client (ETag / seq) so the phone path loads fast after the first visit.
- **Seeding**: `scripts/demo.sh` uses the existing `permo` CLI (actor create, account create, pack publish, site create) and the HTTP API (role grants, starting permits) — the same pattern as the earlier throwaway preview — then starts `permo serve` with `web_root` set. Playwright reuses a programmatic version of the same seed against a fresh test database.
- **Types**: TypeScript types generated from `/api/openapi.json` where schemas are concrete; event bodies typed by hand in one module, checked by a contract test against recorded server output.

### 7.4 3D view
- Spaces as translucent volumes coloured by verdict (green / amber / red + pattern or icon for colour-blind users), levels stackable/filterable, orbit/pan/zoom, click/tap to select; selected space shows the decision panel (verdict, reasons with messages, required controls, related permits).
- Permit volumes and closed areas drawn as outlined volumes, toggleable.
- Work-type and time selector drive `verdict-map`; time defaults to now and follows the clock (re-query on tick events).
- A 2D list of spaces with verdicts sits beside / below the 3D view (also the accessible alternative and the phone fallback).

### 7.5 Signing dialog (one component, every signed action)
Statement text (full, scrollable) → "I have read this" → password field → submit: get ticket, send action with the displayed statement's hash → show outcome: success, or the recorded refusal translated to plain words (Forbidden with needed roles, Blocked with the decision's reasons, StatementMismatch → "the statement changed, please read again", stale re-auth → retry). The password is cleared immediately after the ticket request.

### 7.6 Look and feel
Calm, industrial, high-contrast; the safety colours are reserved for verdicts and emergency override (nothing else uses red/amber/green). Phone: large tap targets, one task per screen. Detailed visual design is left to the builder (frontend-design guidance applies), with a review by the owner on screenshots before the plan's last task.

### 7.7 Demo data
A seed command/script creates the demo building, the people (requester, area authority, issuer, override authority, admin) and a starting scenario (gas-line work active) so the app can be shown in one command. Test-only passwords, documented as such.

## 8. Testing
- Unit/component tests (Vitest) for the stream client (reconnect, resync, revoked, staleness → grey), signing dialog, outcome rendering, forms.
- Server endpoint tests in Rust (`#[sqlx::test]`) for `model`, `catalog`, `members`, static serving and CSP.
- End-to-end (Playwright, real server + DB): sign in → map shows plant room red for hot work → reasons shown → full permit life with signing → second browser context sees updates live → override with expiry → check here on a phone viewport. Accessibility check (axe) on main screens.
- `scripts/check.sh` gains the web lint/typecheck/test steps (e2e may be a separate script).

## 9. Left to the builder
Exact component structure, styling system, 3D camera/lighting details, icons, copy wording (plain, short), how the box-drawing tool for permit volumes works (start: pick a space's shape, or numeric box), chunking strategy, exact staleness threshold within the stated intent.

## 10. Open for later
IFC import, pack editor, role management UI, offline/queued actions for the field, embedding the UI into the binary, notifications.
