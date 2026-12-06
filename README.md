<div align="center">

<img src="docs/brand/permo-mark.svg" width="96" alt="Permo" />

# Permo

### Permit-to-work with a 3D site map. Every step is checked against the work around it, recorded and explainable.

Plan hot work, confined-space entry, electrical and gas-line work on a map of the building.<br />
Permo says which spaces are safe for which work right now and why, and keeps a tamper-evident record of every step.

[![Open the demo](https://img.shields.io/badge/Open_the_demo-azarcore.github.io%2Fpermo-2563eb?style=for-the-badge)](https://azarcore.github.io/permo/)

[![Licence: Apache 2.0](https://img.shields.io/badge/licence-Apache_2.0-blue)](LICENSE)
![Built with Rust](https://img.shields.io/badge/built_with-Rust-b7410e)
![PostgreSQL](https://img.shields.io/badge/stores_in-PostgreSQL-336791)
![React](https://img.shields.io/badge/web_app-React-087ea4)

[Features](#features) · [Try it](#try-it-in-a-minute) · [FAQ](#faq) · [Run it yourself](#run-it-yourself) · [Contributing](#contributing)

</div>

<br />

<p align="center"><img src="docs/screenshots/hero.png" alt="Permo's map on a computer, with every space marked allowed or not allowed for gas line work, and Check here on a phone answering No for hot work in the level 1 plant room" /></p>

<br />

On a busy site, the dangerous moment is when two jobs that are each fine on their own meet: hot work above a
gas line being opened, a confined-space entry next to a room whose air just failed a test. Permo keeps every
permit, isolation, gas test and training record for a site in one place and checks each new step against all of
it. Ask "Can I do hot work here, right now?" and the map answers for every space, with the reasons in plain words.
Each signed step is recorded in a hash-chained log that can be replayed to show exactly why it was allowed or
refused.

<table>
<tr>
<td width="33%" valign="top">

**Plan the work**<br />
Permits from request to close, each step signed with the statement shown first, and the rules for each kind of
work read from a rule pack.

</td>
<td width="33%" valign="top">

**See the conflicts**<br />
A plan and 3D map coloured by what is allowed where, for any work type and time, with the reasons behind every
"No".

</td>
<td width="33%" valign="top">

**Stop it safely**<br />
New hazards suspend the work they affect. Stopping work never needs training, and an emergency override
is time-limited and reported.

</td>
</tr>
</table>

> [!WARNING]
> **Permo is not certified safety software. Validate it with competent people against your own procedures before
> using it on a real site. The demo shows sample data only.**

## Try it in a minute

The demo runs in your browser on data recorded from a sample building. Nothing you do is saved.

1. **[Open the demo](https://azarcore.github.io/permo/)** and sign in as **alice** with the password `demo`.
   Every sample person uses that password.
2. On the **Map**, click the work type in "Can I do … right now?" and pick **Hot work**. Every space turns
   red except the level 3 roof access, which is allowed with controls: gas-line work is under way in the level 2
   plant room. Click a space to see why.
3. Open **Permits** and then **GAS-1**: where it stands, the gas supply it keeps isolated and the history of its
   signed steps.
4. On a phone (or a narrow window), open **Check here**, pick the **Level 1 plant room** and **Hot work**. The answer
   is one word, **No.**, with the first reason, *Gas line work GAS-1 is under way here*: its hazards reach down
   from the level 2 plant room. **Why** shows the rest, including the failed gas test of the air in that room.
5. Sign out, sign in as **fiona** and open **Help**. Her fire-watch training has expired; the guide explains what
   that stops and what she can still do.

## Features

### 3D map and verdicts

<table>
<tr>
<td width="46%" valign="top">

- **One question:** "Can I do *work* *right now*?" — or at a time you pick, with an optional end. The answer is
  shown for every space at once.
- **Plans or 3D:** a floor plan per level drawn to scale, or a cutaway blueprint model with the levels pulled
  apart. The list of spaces beside it works the same in both views.
- **Three answers:** "Yes", "Yes, with controls" or "No, not right now". Each is shown by colour, pattern, icon
  and words, never colour alone.
- **Reasons in plain words,** one line per cause, such as *Gas line work GAS-1 is under way here*. The server's
  own message, the permits involved and the controls needed are one click away.
- **Never stale:** if the live feed drops or falls behind, every answer turns grey "Not current" until it is fresh.
- Locked-out systems and unsafe air are marked on the map, on top of the verdict.

</td>
<td width="54%" valign="top">

<img src="docs/screenshots/map-3d.png" alt="The 3D cutaway on the hot work question, with the level 1 plant room picked and marked unsafe air" />

</td>
</tr>
</table>

### Permits and signing

<table>
<tr>
<td width="54%" valign="top">

<img src="docs/screenshots/permit.png" alt="Permit GAS-1, gas line work in the level 2 plant room, active, with the area authority's Suspend action and its isolation" />

</td>
<td width="46%" valign="top">

- **The full life of a permit:** request, approve, issue, suspend, resume, hand over, complete, close, and
  reject or cancel.
- **Roles from the rule pack:** requester, area authority, issuer, fire watch, gas tester, isolation authority,
  override authority, competency assessor. Each step is offered only to the roles that may take it.
- **Signed steps:** before each one you read the pack's statement, tick that you have read it and re-enter your
  password. A refused step is recorded too, with its reason.
- **Handover takes both people:** the holder offers it, the new holder accepts it, each signing.
- **Controls** such as a fire watch or a gas test must be confirmed before the permit can be issued.

</td>
</tr>
</table>

### Conflicts and hazards

- Each kind of work **creates hazards** (sparks, ignition, flammable atmosphere…) that **reach** a set distance
  and number of storeys from where it happens, and is **sensitive** to others. Work is refused where a hazard it is
  sensitive to reaches it.
- A **simultaneous-operations matrix** in the rule pack says which kinds of work may run side by side, which need
  controls, and which never.
- **Area closures** turn every space in the area red until it is reopened.
- **Changes re-check the work around them.** A new closure, a failed gas test, a lost isolation or a new rule
  pack version re-checks running permits, and the ones now unsafe are suspended by the system with the reason.
  A suspended permit stays suspended until someone resumes it, and resuming is checked again.
- **Fail closed:** an unknown work type, a broken shape or a rule that errors is a "No", never a "Yes". A rule
  pack with a gap in its matrix is refused when it is loaded.

### Isolations

<table>
<tr>
<td width="46%" valign="top">

- **Systems** (an electrical board, a gas supply) with the spaces they serve and their isolation points.
- **Isolation certificates:** plan, lock each point, verify. Every step is signed and shows who did it and when.
- A permit that needs a system isolated **cannot be issued or resumed** until it has joined a verified
  certificate covering it.
- Work that needs a system **live** is refused while anything holds it.
- **Anyone on site can report an isolation lost.** The permits joined to it are suspended at once.

</td>
<td width="54%" valign="top">

<img src="docs/screenshots/isolations.png" alt="The Isolations screen as the isolation authority, with the gas supply locked out under ISO-1" />

</td>
</tr>
</table>

### Gas tests

<table>
<tr>
<td width="54%" valign="top">

<img src="docs/screenshots/gas.png" alt="The Gas tests screen as the gas tester: the level 1 plant room's air is unsafe after a failed test" />

</td>
<td width="46%" valign="top">

- **Record a test** per room, with a reading for every gas in the pack. A reading outside its limits is flagged
  as you type.
- A pass makes the room **clear until** a set time. A fail, or anyone's **report of gas**, makes its air
  **unsafe**, and work sensitive to that gas is refused there.
- Only a complete passing test clears unsafe air. An incomplete test is never evidence.
- Permits with a gas-test control show which rooms a pass covers and which it doesn't. When a pass runs out,
  the permits relying on it are suspended.

</td>
</tr>
</table>

### Training

<table>
<tr>
<td width="46%" valign="top">

- The rule pack says which **courses** each role needs, and for how long they count. Permit holders can need
  them too (hot work, confined-space entry).
- **Competency assessors record and withdraw training,** each record signed. Nobody records their own.
- **A lapse stops new risk, not stopping work.** With a course expired you keep the role but can't issue,
  approve, pass a gas test or lock an isolation in it. You can still suspend or close a permit, report gas or
  report a lost isolation.
- **People** and **Me** show what is current, what expires within 30 days, and what has expired.

</td>
<td width="54%" valign="top">

<img src="docs/screenshots/people.png" alt="The People screen as the competency assessor, with Fiona's fire watch expired" />

</td>
</tr>
</table>

### Emergency override

- An **override authority** can let a blocked permit go ahead in an emergency, for a set time (at most 120
  minutes in the sample pack), with a reason and a category, signed.
- The override has a countdown. When it ends, the permit returns to where it was, never plain active.
- It never covers unsafe air, a missing gas test, a missing isolation, a locked-out system the work needs live, or
  a holder's lapsed training.
- Every override is listed in the **Overrides** report.

### Check here

<table>
<tr>
<td width="38%" valign="top">

<img src="docs/screenshots/check-here-phone.png" alt="Check here on a phone: No, hot work is not allowed in the level 1 plant room right now" />

</td>
<td width="62%" valign="top">

- **Made for the phone in your pocket:** pick where you are, pick the work, get one word — **Yes.** or **No.** —
  and the first reason, with the rest behind "Why".
- The answer is on screen without scrolling, above the tab bar.
- **Air here** and **Locked out here** cards below the answer. Report gas or a lost isolation from them in two
  steps.
- Each check is recorded in the site log.

</td>
</tr>
</table>

### Help

<table>
<tr>
<td width="46%" valign="top">

- **A guide**, one article per job, with **Your jobs** picked from the roles you hold.
- **A FAQ for every refusal and every reason** the server can give. Tests check that none is missing.
- **"Why?"** beside each refusal and reason opens the answer in a sheet, with the lines you were looking at
  first.
- Help never suggests a way around a check.

</td>
<td width="54%" valign="top">

<img src="docs/screenshots/help.png" alt="The help article on what happens when your training is not current" />

</td>
</tr>
</table>

## How Permo keeps records

- **Every change is an event** in an append-only log per site in PostgreSQL. Each event carries the hash of the
  one before it, so altering, removing or reordering an event breaks the chain.
- **Opening a site checks its log.** The hash chain is verified from the first event, then the log is replayed.
  Events written by the running engine, or by an older engine it reproduces exactly, are re-run and must produce
  the same event byte for byte, so their decisions and outcomes are re-proved: an edit without re-hashing breaks
  the chain, and a changed decision that was re-hashed fails the re-run.
- **What that does not cover:** events before the checkpoint a replay starts from are checked by the hash chain
  only. Stretches written by an older engine that the running one cannot reproduce exactly (a breaking upgrade) are
  applied as recorded, after consistency checks, not re-proved. And nothing anchors the chain outside the
  database, so someone with full control of it could rewrite the log consistently from the start. See
  [`docs/operations.md`](docs/operations.md#verifying-a-sites-log) and hazards H8 and H21 in
  [`docs/safety/hazard-log.md`](docs/safety/hazard-log.md).
- **Across engine versions:** an upgrade is itself recorded in the log, with the re-checks it made. Older events
  are re-run under the new engine wherever it can reproduce them exactly. `permo events verify --site <site>`
  checks a log without changing it, and `--recheck` lists any older decision the current engine would make
  differently.
- **Times come from the database clock,** never from a phone or a client.
- **Personal data can be erased.** Events name people only by an opaque id. Names, logins and training
  certificate texts are kept outside the log, so `permo actor erase <id>` removes them while the chain still
  verifies and the log still replays. Erasing someone also disables their login.

## FAQ

<details>
<summary><b>Is it certified?</b></summary>

No. Each safety requirement in [`docs/safety/requirements.md`](docs/safety/requirements.md) is proven by a named test,
and [`docs/safety/hazard-log.md`](docs/safety/hazard-log.md) lists the hazards and the risks left over. That is a start
towards certification, not certification. Validate Permo with competent people against your own procedures before
using it on a real site.
</details>

<details>
<summary><b>Why does work go red?</b></summary>

Because something in the site makes it unsafe there at that time: a hazard from other work reaching it, the rule
pack's matrix forbidding the two kinds of work together, a closed area, unsafe air, or a system it needs live being
locked out. Permo also says "No" whenever it can't be sure: an unknown work type, a broken shape or a rule that
fails. Click the space, or **Why?** beside a reason, to see which.
</details>

<details>
<summary><b>What happens when training expires?</b></summary>

The person keeps their role but can't use it to start or continue risk: no issuing, approving, passing gas tests or
locking isolations until the course is recorded again. They can always stop work: suspend, cancel or close a permit,
report gas, report a lost isolation. A permit already running keeps running when its holder's training lapses, but
once it stops it can't be resumed until the holder is current again.
</details>

<details>
<summary><b>Can I run it offline?</b></summary>

Permo runs on your own server and database and calls no outside services, so it works on a site network with no
internet. Phones and computers need to reach that server, though. When the connection drops, the map and Check
here turn every answer grey "Not current" instead of showing an old answer as if it were current.
</details>

<details>
<summary><b>Does the demo save anything?</b></summary>

No. The demo is the same web app reading data recorded from the sample building. Signing, approving, recording a
test or training, and every other change end in "This is a demo — nothing is saved". Times are shifted so the
recording looks current, but the answers are the recorded ones, not worked out again. Your sign-in is kept only in
that browser tab.
</details>

## Where it's heading

**Done**

- [x] Decision engine, rule packs and the hash-chained, replayable log
- [x] Permits with signed steps, handover and controls
- [x] Plan and 3D map of verdicts, Check here on a phone
- [x] Area closures and the emergency override
- [x] Isolations (lockout/tagout)
- [x] Gas tests and gas reports
- [x] Training records and what a lapse stops
- [x] In-app help for every refusal and reason
- [x] Several server instances on one database, with rolling engine upgrades
- [x] A browser demo on recorded sample data

**Ideas for next**

- [ ] Import the building from an IFC model instead of drawing spaces by hand
- [ ] Rule packs for construction sites and process plants
- [ ] A rule pack editor
- [ ] Reports and exports, and single sign-on
- [ ] Live readings from gas sensors
- [ ] Walls and shafts that reduce how far a hazard reaches

## Run it yourself

You'll need Docker (for PostgreSQL), [Rust](https://rustup.rs) through `rustup`, Node.js 24 with pnpm, and Google
Chrome for the browser tests. The Rust version is pinned in `rust-toolchain.toml`, and `rustup` installs it on the
first build.

Start PostgreSQL 17 on port 55432, in a container named `permo-test-db`:

```bash
scripts/test-db.sh up
# the same as: docker run -d --name permo-test-db -e POSTGRES_PASSWORD=permo -p 55432:5432 postgres:17
```

Build and run the demo building, seeded with sample people, permits, an isolation and gas tests, at
http://127.0.0.1:8080:

```bash
scripts/demo.sh
```

The people are listed when it starts. They share one test-only password, `DEMO_PASSWORD` in
`scripts/demo-seed.mjs`; never use it for anything real. `--db <url>` and `--bind <host:port>` pick another
database and address. Steps to try, and how to start over, are in [`docs/web-ui.md`](docs/web-ui.md#run-the-demo).

For hot reload while you work on the web app, keep the demo running and start Vite in a second terminal (it
proxies `/api` to the demo):

```bash
pnpm -C web dev        # http://localhost:5173
```

Check everything (formatting, lints, every Rust and web test, the safety-requirement trace), then run the
browser tests against a real server:

```bash
scripts/check.sh
scripts/e2e.sh
```

Build the browser demo into `web/dist-demo` and test it:

```bash
pnpm -C web build:demo
scripts/e2e-demo.sh
```

`scripts/publish-demo.sh` pushes that build to the `gh-pages` branch for GitHub Pages (`--dry-run` stops before
the push). Running Permo for real, with several instances, upgrades and log checks:
[`docs/operations.md`](docs/operations.md).

### How it's put together

| Part | What it does |
| --- | --- |
| [`permo-core`](crates/permo-core) | Shared types: ids, times, the verdict lattice (Green < Conditional < Red) and decisions, gas readings, isolation needs. |
| [`permo-spatial`](crates/permo-spatial) | Building geometry: shapes, levels, how far a hazard reaches, and an index of where work reaches. |
| [`permo-pack`](crates/permo-pack) | Loads and validates rule packs; a broken rule set is never allowed to decide. |
| [`permo-module`](crates/permo-module) | The module registry: modules contribute constraints and can only add restriction. |
| [`permo-engine`](crates/permo-engine) | Decision engine: site state, picking the candidates, and the fail-closed join of every constraint's verdict. |
| [`permo-runtime`](crates/permo-runtime) | Composes the site, engine, building model and permit book into one single-writer object; every change triggers re-checks. |
| [`permo-events`](crates/permo-events) | Event bodies, their canonical encoding and the hash chain of the tamper-evident log. |
| [`permo-store`](crates/permo-store) | PostgreSQL store: the append-only, hash-chained log per site, published packs, and the erasable actor table. |
| [`permo-service`](crates/permo-service) | One site's in-memory state backed by its log: verifies and replays it on open, runs each command in the site's locked write. |
| [`permo-server`](crates/permo-server) | The HTTP server: REST API, live stream, sign-in and signing tickets, several instances on one database, the web app. |
| [`permo-cli`](crates/permo-cli) | The `permo` command: `serve`, migrations, packs, sites, accounts, log verification, erasure and scenario runs. |
| [`modules/`](modules) | The rules: zones and area closures, permits, conflicts, isolations, gas tests and competency. |
| [`packs/`](packs) | Rule packs. `facility-maintenance` defines the work types, hazards, matrix, roles, courses, gases and statements. |
| [`scenarios/`](scenarios) | Scenario files that run whole situations through the engine and the log (`permo scenario run`). |
| [`web/`](web) | The React web app (Vite, TypeScript, Tailwind, three.js for 3D) and its demo mode. |

The web app never decides safety. Verdicts, allowed actions and outcomes all come from the server, and the rules
live in plain Rust crates with fast native tests.

## Contributing

Ideas, bug reports and pull requests are welcome. Please open an issue first for anything large, so we can agree on
the approach.

Before sending a change, run `scripts/check.sh`. It runs, among others:

```bash
cargo fmt --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
scripts/trace.sh
pnpm -C web lint
pnpm -C web typecheck
pnpm -C web test
```

The store tests need PostgreSQL: set `DATABASE_URL`, or have Docker running and the script starts the test
container. Changes to the web app should also pass `scripts/e2e.sh`.

New behaviour comes with a test in the crate or module that owns the rule. A new safety requirement gets an id in
`docs/safety/requirements.md` and a test named after it, which `scripts/trace.sh` checks. All user-facing text in
the web app is in `web/src/copy.ts`.

## Licence

Copyright © 2026 azarcore

Licensed under the [Apache License, Version 2.0](LICENSE). You may use, change and share Permo, including in your
own products, as long as you keep the copyright notice and the licence, and note any changes you make. It comes
**without any warranty**; see the [licence](LICENSE) for the details.

**Permo is not certified safety software. Validate it with competent people against your own procedures before
using it on a real site. The demo shows sample data only.**
