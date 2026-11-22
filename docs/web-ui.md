# Permo web UI

The web app in `web/` (Vite + React + TypeScript) shows which spaces are safe
for which work, right now, and why, and runs the permit workflow against the
real server. Design: `docs/design/2026-11-22-permo-web-ui-design.md`.

The UI never decides safety: verdicts, allowed actions and outcomes are the
server's. When the live feed is not current, every verdict is grey
"Not current" (SR-WEB-001).

## Run the demo

Needs PostgreSQL (the test container: `scripts/test-db.sh up`), Rust, Node 20
and pnpm.

```sh
scripts/demo.sh                    # http://127.0.0.1:8080
scripts/demo.sh --bind 127.0.0.1:9090 --db postgres://postgres:permo@localhost:55432/permo_demo
```

It builds the web app and the server, creates the database `permo_demo` if it
does not exist, seeds it and serves the app until Ctrl-C. A re-run reuses the
database (every seed step skips what exists). To start over, drop it:
`psql postgres://postgres:permo@localhost:55432/postgres -c 'DROP DATABASE permo_demo'`.

The seed (`scripts/demo-seed.mjs`) creates the demo building
(`scenarios/sites/demo-building.toml`) with the facility-maintenance pack, and
these people:

| Username | Role at the demo site |
|----------|-----------------------|
| `root`   | site admin |
| `alice`  | requester |
| `bob`    | area authority |
| `ivan`   | issuer |
| `olga`   | override authority |
| `fiona`  | fire watch |
| `gary`   | gas tester |

All demo and end-to-end accounts share **one test-only password**:
`DEMO_PASSWORD` in `scripts/demo-seed.mjs`. It is not a secret; never use it
for a real account or site.

Starting scenario: permit `GAS-1` (gas-line work, alice) is active in the
level 2 plant room for 11 hours from seeding. Pick "Hot work" on the map:
the plant room, the rest of level 2 and level 1 are red ("flammable-atmosphere
from permit:GAS-1 reaches the requested work"); the level 3 roof access stays
green. After 11 hours GAS-1 expires; drop the database and re-run to reset.

A walk-through: as alice create a hot-work permit in the level 3 roof access
and request it (each signed step shows the statement before asking for the
password); as bob approve it; as ivan issue it. Open the same permit in a
second window to watch it change live. As bob, close an area (map screen,
"Close an area") to turn its spaces red. As olga, override a hot-work permit
blocked by the gas-line work; the overrides report (bob, root) lists it.

## Development

```sh
scripts/test-db.sh up
cargo run -p permo-cli -- serve --config <config.toml>   # API on the config's bind
PERMO_API=http://127.0.0.1:8480 pnpm -C web dev          # Vite on :5173, proxies /api
```

The Vite dev server proxies `/api` to `PERMO_API` (default
`http://127.0.0.1:8080`, the demo's address): `scripts/demo.sh` in one
terminal and `pnpm -C web dev` in another gives hot reload against seeded
data. A minimal server config:

```toml
bind = "127.0.0.1:8480"
database_url = "postgres://postgres:permo@localhost:55432/permo_dev"
# web_root = "web/dist"   # serve the built app from the server
```

Checks (also run by `scripts/check.sh`): `pnpm -C web lint`,
`pnpm -C web typecheck` (app and e2e), `pnpm -C web test` (Vitest unit tests,
`web/src/**/*.test.ts(x)`).

All user-facing strings live in `web/src/copy.ts`; theme colours in
`web/src/theme.css` (safety colours only for verdicts and the emergency
override).

## Regenerate the API types

`web/src/api/schema.d.ts` is generated from the server's OpenAPI document
(no server or database needed):

```sh
pnpm -C web gen-api      # runs `permo openapi | openapi-typescript`
```

Commit the result. Event bodies are typed by hand in `web/src/api/events.ts`;
the end-to-end test `event_bodies_match_types` checks them against the real
server's stream.

## End-to-end tests

```sh
scripts/e2e.sh                     # all end-to-end tests
scripts/e2e.sh -- -g override      # Playwright arguments after --
scripts/e2e.sh --screenshots       # refresh docs/web-ui/screenshots/
```

`scripts/e2e.sh` builds everything, creates a fresh database
`permo_e2e_<random>` on the test PostgreSQL (`E2E_PG`, default
`postgres://postgres:permo@localhost:55432`), seeds it, starts `permo serve`
with the built app on a free port, runs Playwright (`web/e2e/`, config
`web/playwright.config.ts`) and on exit stops the server and drops the
database. Playwright drives the installed Google Chrome (`channel: "chrome"`);
no browser is downloaded. Failure traces go to `web/test-results/`
(git-ignored); open one with `pnpm -C web exec playwright show-trace <zip>`.

The tests (`web/e2e/workflow.spec.ts`) run in order against one site: the map
shows the plant room red with the server's reasons (SR-WEB-002), a full permit
life with signing, a second window updating live, check here on a phone
viewport (no horizontal scroll, 44 px targets), a concurrent transition shown
as a recorded refusal, closing an area, a refused live feed greying the map
(the stream is refused and the page reloaded, so it never connects; a live
connection cut mid-session, a stale feed and a resync are covered by the
Vitest tests in `web/src/live/LiveProvider.test.tsx`, SR-WEB-001), an
emergency override with its countdown and report, every streamed event body
matching its type, and an axe scan (no serious or critical WCAG 2.1 AA
violations) of sign-in, map, permits, permit detail and check here.

## Screenshots

`docs/web-ui/screenshots/` holds desktop and phone screenshots of each main
screen for review (`scripts/e2e.sh --screenshots` refreshes them).
