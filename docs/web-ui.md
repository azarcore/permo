# Permo web UI

The web app in `web/` (Vite + React + TypeScript) shows which spaces are safe
for which work, right now, and why, and runs the permit workflow against the
real server. Design: `docs/design/2026-11-22-permo-web-ui-design.md`; the
redesign (question-first map, plans and 3D, plain words, phone tab bar):
`docs/design/2026-11-23-permo-ui-redesign-design.md`; the rebuild
on Tailwind and shadcn/ui (sidebar shell, Overview, three columns):
`docs/design/2026-11-24-permo-ui-shadcn-design.md`.

The UI never decides safety: verdicts, allowed actions and outcomes are the
server's. When the live feed is not current, every verdict is grey
"Not current" (SR-WEB-001).

## Layout

Every site screen sits in a **shell** (`web/src/app/Shell.tsx`): a sidebar
(Overview, Map, Permits with the count of open permits, Check here, and for
safety managers Overrides and Areas), and above the page a top bar with the
breadcrumb (site / section / item), the search ("Find a permit or room"), the
live status and the account avatar (who is signed in, roles, sign out). The
sign-in page and the site picker are outside the shell.

- **Overview** (`/sites/<site>`, the home of a site) opens with a hero: the
  site and date, a one-sentence headline ("Two permits are waiting on you.",
  "Nothing is waiting on you."), a summary of the verdict map, and the
  **mini-map** beside it (under it on a phone). Below are four counts (open
  permits, waiting on you, active overrides, closed areas), the permits that
  wait on you, the overrides in effect, and **Today on site**. The numbers and
  sentences come from the server's lists; nothing is decided here. See
  "The Overview" below.
- **Map**: three columns on a wide screen: the question and the spaces, the
  plan or 3D view, and the answer panel.
- **Permits**: a three-column workspace: the queue (a table with Open / Closed
  / All), the selected permit, and its context (details, controls, last
  decision, history). Under 48 rem (768 px) the columns stack.
- **On a phone** (under 768 px) the sidebar is a sheet behind a menu button and
  a bottom tab bar (Map, Check here, Permits, Me) takes its place for the main
  places; search sits behind an icon.

Screenshots: `overview-desktop.png`, `overview-phone.png`,
`permits-workspace-desktop.png` and the others in `docs/web-ui/screenshots/`.

## Styling: Tailwind and shadcn/ui

The app is styled with Tailwind CSS v4 and shadcn/ui (style "new-york", config
in `web/components.json`).

- `web/src/index.css` imports Tailwind and defines the design tokens: the
  shadcn ones (`--background`, `--primary`, `--ring`, ...) and the Tailwind
  colour names mapped from them. The action colour is blue (`--primary`
  `#2563EB`, white text; `--ring` the same blue). Blue is never a verdict.
- `web/src/theme.css` holds the safety colours as custom properties
  (`--ok`, `--ctl`, `--no`, their `-bg` tints, and the grey pair `--unk`,
  `--unk-bg`), exposed to Tailwind as `verdict-ok`, `verdict-ctl`, `verdict-no`,
  `verdict-unk` (and `-bg`) and `emergency`.
- shadcn/ui components, as generated, are in `web/src/components/ui/`
  (Button, Badge, Card, Dialog, Sheet, Popover, Table, Tabs, Toggle, ...). Add
  more with `pnpm -C web dlx shadcn@latest add <name>`. App components are in
  feature folders: `app/` (shell, sidebar, top bar, tab bar, brand mark),
  `map/`, `permits/`, `check/`, `sign/`, `override/`, `areas/`, `screens/`,
  `verdict/`, `outcome/`.
- The font is Plus Jakarta Sans (variable), self-hosted from
  `@fontsource-variable/plus-jakarta-sans`, so the strict CSP
  (`default-src 'self'`) holds and no external request is made. Headings are
  weight 800 at -0.02em.

### The soft surfaces

The look is "Soft product": a white **canvas** (the main content, radius 24,
a soft shadow) on a soft grey **page** (`--canvas`, `#F6F7FB`) beside the
sidebar; full-bleed on a phone. Tokens in `web/src/index.css`:

- `--tile` (`#F7F8FC`): tiles inside a card or the canvas.
- `--hairline` (`#EDEEF5`): card outlines and dividers.
- `--icon-tile` (`#ECEEF6`): the tile behind each navigation icon.
- `--pill` (`#EEF4FF`): the blue tint of an id pill.
- `--edge` (`#D9DDEA`): a drawn outline a step stronger than a hairline (the
  mini-map's slabs).
- Text `#14172B`; muted text `#5B6078` (at least 4.5:1 on white and on the page).
- Radii: 12 for controls, 18 for cards and tiles, 20 for the hero, 24 for the canvas.

The styles every screen shares are in `web/src/app/soft.tsx`: `SOFT_CARD` (a
card: radius 18, hairline, no shadow), `TILE`, `CARD_TITLE` (800, tight
tracking), `DARK_BUTTON` (the dark row button, 44 px tall on a phone),
`ID_PILL` (the class) and `IdPill` (a permit or area id in monospace on the
pill). They are display only; no safety colour lives there.

### The safety-colour guard

The safety colours are used only for verdicts and the emergency override. Two
tests keep it so:

- `web/src/theme.test.ts` checks the stylesheets: a rule outside verdict,
  override, room and `:root` selectors may not use them.
- `web/src/theme.guard.test.ts` checks the source: a safety colour utility
  (`bg-`, `text-`, `border-`, `ring-`, `fill-`, `stroke-`, ... followed by
  `verdict-ok|ctl|no[-bg]` or `emergency`) may appear only in the files of
  `SAFETY_UTILITY_FILES`: `verdict/Verdict.tsx`, `map/PlanSheets.tsx`,
  `map/AnswerPanel.tsx`, `map/Scene3D.tsx`, `map/SpaceList.tsx`,
  `check/PhoneVerdict.tsx`, `override/OverrideDialog.tsx`,
  `override/Countdown.tsx`, `override/OverridesReport.tsx` and
  `permits/PermitDetail.tsx` (its "Right now" verdict and override block only).
  Grey (`verdict-unk`) is not a safety colour. `components/ui` and tests are not
  scanned. To use a safety colour in a new file, show a verdict through the
  `Verdict` component instead; add a file to the list only for a new kind of
  verdict display, and say why in the review.

## The Overview

- **Hero**: a gradient panel (`linear-gradient(120deg, #EEF4FF, #F5F0FF,
  #FFF6EE)` from the `--hero-*` tokens in `web/src/index.css`, radius 20). The
  headline counts the permits that wait on you, with singular and plural
  wording; while the permits are not current it says "Permits may not be
  current." instead of a count. The summary under it says how many spaces allow
  the current work "right now"; while the data is not current, the verdict map
  or the site model is still loading, or there are no rooms, it says "The map
  is not current.", never a count (never "0 of 0").
- **Spaces** are counted one way everywhere (`roomSpaces` in
  `web/src/map/plan.ts`): spaces on a level that are neither levels nor
  containers, exactly what the plans and the mini-map draw. The sidebar's site
  card ("3 levels · 4 spaces" for the demo building) and the hero summary use
  the same set.
- **Mini-map** (`web/src/map/MiniMap.tsx`): an isometric SVG of the levels,
  drawn from the same verdict map as the map screen. A room with no verdict is
  grey and dotted, never green; open permits are blue outlines. It is one link
  to the map, named "Site map right now. Open the map"; its visible caption sits
  beside the link so the link's name is its label alone, and the link is
  described by that caption, so "Not current" reaches a screen reader too.
- **Today on site** (`web/src/screens/SiteActivity.tsx`): the latest events as
  one sentence each with a letter-initial avatar and a time. An actor not in
  the member list is "Someone", an unknown event kind gets a neutral sentence;
  a raw id never shows. An area is named by its label, closed and reopened
  alike (its id when the area list no longer has it). The account avatar in
  the top bar uses the same initials.
- **Avatars** take a colour from a fixed palette by a hash of the actor id:
  violet `#7C3AED`, sky `#0369A1`, indigo `#4F46E5`, fuchsia `#A21CAF`, slate
  `#475569` (the spec's `#8B5CF6`, `#0EA5E9`, `#6366F1`, `#D946EF` and `#64748B`
  darkened so white initials keep 4.5:1). Never a safety colour.

## The logo

The mark is a blue permit tag with a white "P" (`docs/brand/permo-mark.svg`,
and `permo-mark-mono.svg` for one-ink use; rules in `docs/brand/README.md`).
The app draws it with `web/src/app/BrandMark.tsx`, and the favicon is
`web/public/favicon.svg`.

## What the screens show

**The map** asks a question: "Can I do *work* *right now*?" Each blank is a
button: the work type opens a list; the time offers "Right now" or "At a time"
and an optional end. The answer is shown for every space in one of two views,
chosen with the Plans / 3D switch (remembered on this device in
`localStorage` key `permo.mapView`; Plans is the default):

- *Plans*: one floor plan per level, drawn to one scale. Each room is a button
  named "<room>, <verdict>" and is coloured, patterned and outlined by its
  verdict, never colour alone. A level's title is a button too, with its
  verdict as a chip.
- *3D*: a cutaway model, levels pulled apart, rooms as solid volumes, drawn
  as a blueprint: white lines on a deep blue sheet. Rooms keep their verdict
  fills and patterns, work under a permit is a white block, closed areas have
  dashed edges. The lowest level has dimension lines giving its width and
  depth in metres, dashed column lines join the levels, a north arrow turns
  with the model, and level labels always stay inside the canvas. It is loaded
  on demand (three.js is in its own chunk) and needs WebGL; if it cannot run,
  the list of spaces remains. The list of spaces under the map picks a room in
  either view and is the accessible alternative to the drawing.

Selecting a room shows the answer panel: "Yes", "Yes, with controls" or "No,
not right now" ("No, not at that time" for a picked time), then the reasons in
plain words, one line per cause (for example "Gas line work GAS-1 is under way
here. Hazards: flammable atmosphere, ignition, sparks."). The server's own message and its source
(for example `permit:GAS-1`) are behind **Details** on each line, the permits
involved link to their pages, and the controls needed are listed. The words are
a rephrasing of the server's reasons; the verdict itself is never inferred.

**Permit** pages are a tag: the permit id, a title such as "Gas line work in
the level 2 plant room", a step bar (Requested, Approved, Active, Closed, the
current step marked, with a side mark such as "suspended by the system"), and a
"Waiting on" panel with the actions the server allows you.

**Areas** (closing and reopening an area) is its own screen, `/sites/<site>/areas`,
linked from the map toolbar and from Me for safety managers.

**Isolations** (lockout/tagout) is its own screen, `/sites/<site>/isolations`,
in the sidebar for everyone with a role at the site. It lists the systems
(name, id, kind, the spaces each serves, its isolation points with where and
how each is isolated, and "Locked out under ISO-1" or "Not locked out") and
the isolation certificates, one card each: state (Draft, Applied, Verified,
Reported lost, Removed), every point with who locked it and when, who verified
it, the permits joined (links), and, once reported lost, by whom, when and
why. Isolation authorities (and site admins) also get "Plan an isolation"
(an id and the systems to lock out), "Define a system" (id, name, kind, the
spaces it serves, one or more points), a "Lock <point>" button per unlocked
point of a Draft, "Verify isolation <id>" once every point is locked, "Remove
isolation <id>" once no permit is joined, and "Retire <system>" for a system
nothing holds. Everyone with a role sees "Report lost isolation" on a
certificate that holds: what was found, then the signature. Every action goes
through the signing dialog and its recorded outcome is shown on the card;
who may do what is the server's call. States and "Locked out" are ink on grey,
never a verdict colour.

On a **permit** that names systems, an "Isolation" card lists each system with
its need: needed isolated reads "Isolated under ISO-1" or "Isolation missing"
and why (no verified isolation yet, a verified one not joined, or a joined one
reported lost); needed live reads "Not locked out" or "Locked out under ...".
"Join isolation <id>" and "Leave isolation <id>" follow the server's
`can_join` / `can_leave`. While Issue or Resume is offered and a system is
missing, the Waiting on panel says the step will be refused until every system
needed isolated is under a verified isolation the permit has joined, naming
the missing ones (SR-ISO-008).

**Locked-out marking on the map.** A space served by a system that some
certificate holds (from its first locked point, through Verified, and while
reported lost) is marked locked out: on the plans a padlock and a grey diagonal
hatch in `--ink-2` over the room, in 3D the same hatch over the room's volume
with a padlock above it. The marking is never green or red and sits on top of
the verdict fill, so a room can be "Allowed" and locked out at once (the
verdict is about the asked work; the lockout says the system there is held).
"Show isolations (N)" under the drawing turns the marking off and on, and the
legend has "Locked out (padlock, grey hatch)". The overlays are `aria-hidden`:
in words, the room's name becomes "<room>, <verdict>, locked out" and the list
of spaces says "Locked out" under the verdict. A failed or pending read of the
isolations draws no marking and says so. "Check here" shows a "Locked out
here" card for the chosen space (each held system and its certificates) with
"Report lost isolation" for each holding certificate, two steps from the
signature; once one is reported lost the card says so and to stop work on
those systems. The order on the page is fixed: the answer first (the verdict
word, its first reason and "Why", then Check again), the "Locked out here"
card after it, so on a phone the verdict is on screen without scrolling in a
locked-out space too (before a work type is picked, the card follows the list
of work types).

**Gas tests** is its own screen, `/sites/<site>/gas`, in the sidebar for
everyone with a role at the site. It lists every room (leaf space) with its
air: "Never tested", "Clear until <time>", "Test expired at <time>", or
"Unsafe air: Flammable gas" (an ink bar and weight, with the hazards, since
when and the tests and reports behind it), and the latest test; then the gas
tests, newest first (id, room, Pass, Fail or Incomplete in words, the gases
out of limit or not read, every reading, when, who and the instrument, and
"Clear until" for a pass); the reports of gas; and the gases with their safe
limits ("at least 19.5 and at most 23.5 % vol", "below 10 % LEL"). A room
the server said was clear shows "Test expired at <time>" once that time has
passed on the device's clock (re-read every 15 seconds; no event comes when
only time passes), here and in "Air here" on Check here. Gas
testers (and site admins) also get "Record gas test": the room, the
instrument and a reading per gas (empty means not read, so the test is
incomplete). A reading outside its gas's limits is flagged as it is typed
("Out of limit: the safe range is below 10 % LEL. The test will be recorded as
a fail."), and one the server would refuse (not a plain decimal with at most
three decimals) stops the form before signing. Everyone with a role gets
"Report gas": where, which gases and what was noticed. Both go through the
signing dialog and show their recorded outcome. Fail and Unsafe air are said
in words with weight, never a verdict colour.

On a **permit** with a gas-test control (confined-space entry, or work the
matrix allows only after a gas test), the Controls card lists each room of the
work covered by a passing test ("Level 2 office: clear until 16:35 (GT-1)")
and the rooms no pass covers ("No passing gas test: Level 2 plant room"); a
room whose pass has run out on the device's clock moves to the second list.
Work partly outside the mapped rooms says so ("Part of the work is outside the
mapped rooms: no gas test can cover it."). Evidence the server could not give
is never shown as covered. While Issue or Resume is offered and a room is not
covered, the Waiting on panel says the step will be refused until a passing
gas test covers every space of the work, naming them (SR-GAS-012), or, for
work outside the rooms, that it is refused and the permit must be created
again inside the rooms.

**Unsafe-air marking on the map.** A room whose air is unsafe (a failed test or
a report, until a passing test) is marked: on the plans a gas symbol and wavy
lines in `--ink-2` over the room, in 3D the same wavy lines over the room's
volume with a gas symbol above it. Like the lockout marking it is never green
or red and sits on top of the verdict fill: the verdict is about the asked
work (general maintenance stays "Allowed" beside a flammable atmosphere it is
not sensitive to; hot work there is "Not allowed" with the reason "Unsafe air:
Flammable gas 14 % LEL in Level 1 plant room (test GT-3)"). "Show unsafe air
(N)" turns the marking off and on, and the legend has "Unsafe air (gas symbol,
wavy lines)". The overlays are `aria-hidden`: in words the room's name becomes
"<room>, <verdict>, unsafe air" and the list of spaces says "Unsafe air" under
the verdict. A failed or pending read of the gas tests draws no marking and
says so. "Check here" shows an "Air here" card for the chosen space (the air of
each room in it) with "Report gas", two steps from the signature. The order on
the page is fixed: the answer first, then "Air here", then "Locked out here",
so on a phone the verdict is on screen without scrolling.

**People** is its own screen, `/sites/<site>/people`, in the sidebar for
everyone with a role at the site. One card per person: their roles (a role
whose courses are not all current reads "gas tester (can't be used)", with
"Missing for gas tester: Gas testing" in ink with a bar, never a verdict
colour) and their training, newest first: the course, "Current until <day>",
"Expires in <n> days" (the last 30 days, in weight), "Expired on <day>" or
"Withdrawn on <day>", the day passed, the certificate, who recorded it and who
withdrew it and why. Certificate and reason texts are shown only to the
person, competency assessors and site admins. States are re-read against the
device's clock, so a record is never shown current past its last day, and a
role whose course ran out since the server answered is shown as being
rechecked, not usable. Competency assessors and site admins also get "Record
training" (person, course, date passed, the last day it counts, defaulting to
the course's validity, and the certificate reference; yourself is not offered)
and "Withdraw training" on other people's records (a reason, then the
signature). **Me** shows your own training and what expires soon.

A **training refusal** is said in plain words wherever the outcome of a signed
step is shown: "Your gas testing training expired on 3 March 2026" (or "was
withdrawn on ...", or "You have no ... training on record"), then "Needed for
the gas tester role."; for the holder, "The permit holder has no current hot
work training". The permit view also tells an override authority when the
holder's training blocks an override.

**Floor markings.** Under a pack that marks floors (facility-maintenance 0.5.0),
a gas report on a level or the site marks the floor itself. The Gas tests
screen lists such a level as "Floor marking" with its air, and "Record gas
test" offers "Floors (levels and the site)" besides the rooms, with the note
that a floor test clears the floor marking only, each room still needs its own
pass, and it is never evidence for a permit. Check here's "Air here" shows an
unsafe floor marking of the level or site above the chosen room.

**On a phone** (under 768 px) the sidebar is a sheet and a bottom tab bar
offers Map, Check here, Permits (with the count of permits that are not closed,
rejected or cancelled) and Me. "Check here" answers with one full-width word,
"No." or "Yes.", and the first reason; the rest is behind "Why". **Me**
(`/sites/<site>/me`) shows who is signed in, the site and the roles, with links
to Overrides and Areas for safety managers, and sign out.

## Help

In-app help is a guide (one article per job) and a FAQ (the stuck moments,
every refusal and every reason), all in `web/src/help/`. It restates the
safety requirements and the specs; it adds no behaviour and never suggests a
way around a check (no override for unsafe air or training, never signing
under someone else's name). It needs no role.

**Where it appears.**
- The Help screen, `/sites/<site>/help` (sidebar item "Help"), with a search
  box ("Search help"), "Your jobs" (the guide articles for the roles you hold,
  lapsed training included), the guide and the questions people ask.
  `/sites/<site>/help/<article>` is one article.
- A "Help" link in every screen's header, to that screen's guide article.
- A small "Why?" button beside a refusal, a blocked step or a reason line. It
  opens a help sheet (a dialog) with the lines the screen already shows, then
  the answer, then "Open in Help". Escape closes only the sheet (also when the
  refusal itself is in the signing dialog) and focus returns to "Why?". An
  unknown code opens the `generic` answer.

**Add an article.** Articles are typed data (`web/src/help/model.ts`): `id`,
`kind` (`guide` or `faq`), `title`, `summary`, `keywords`, `audience` (role ids
or everyone), blocks of text, and for a FAQ the help keys it `answers`. Names
of roles, courses and controls are written as functions of the `HelpContext`
(`articles/faq/words.ts`) so they use the site's own words and fall back to
generic ones while data loads. Put the file under `web/src/help/articles/`,
add it to `articles/index.ts` (or `articles/faq/index.ts`), and cite in a
source comment the SR ids and spec sections it restates. All strings of the
screens around it stay in `web/src/copy.ts` (`copy.help`).

**Coverage rules** (`web/src/help/coverage.test.ts`, `help.guard.test.ts`):
- every outcome error name the server can record has an answer, and so does
  every reason family (`REASON_FAMILIES` in `web/src/outcome/phrases.ts`) and
  the fixed keys `blocked-step`, `override-blocked` and `generic`;
- every screen with a page header has a guide article, and every article
  link resolves;
- no article suggests a bypass (an override for unsafe air or training) and
  every article has a title, summary and keywords.

**`scripts/error-names.sh`** prints the error names the server can record
(`error_name` in `permo-events/src/dto.rs`, every `error("...")` in
`permo-events` and `permo-service`, and the short list of names recorded
elsewhere, kept in the script). `--check` (run by `scripts/check.sh`) compares
them with `web/src/help/errorNames.json` and fails on any difference. When it
fails, regenerate the file (`scripts/error-names.sh --json > web/src/help/errorNames.json`)
and write the missing answers.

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

`scripts/demo.sh --instances 2` starts two servers on one database (ports 8080 and
8081) and prints both URLs; see `docs/operations.md`.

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
| `iris`   | isolation authority |
| `cara`   | competency assessor |

All demo and end-to-end accounts share **one test-only password**:
`DEMO_PASSWORD` in `scripts/demo-seed.mjs`. It is not a secret; never use it
for a real account or site.

Training first: cara records the courses the pack requires (permit issuer
authorisation for ivan, gas testing for gary, isolation authorisation for iris,
hot work and confined space entry for alice as holder), each passed some months
ago and current. fiona's fire watch was passed 37 months ago and expired on the
9th of last month, so her fire-watch role can't be used (People shows "fire
watch (can't be used)" and "Expired on ..."); she can still report gas or a
lost isolation, which need no training. bob, olga and root need none.

Starting scenario: two systems are defined, `LV-2` "LV board 2" (electrical,
serving the level 2 office, the level 2 plant room and the level 3 roof access;
breakers `CB-2.4` and `CB-2.5` in the plant room) and `GAS-L2` "Gas supply L2"
(process, serving the level 2 plant room; valve `V-12`). Isolation `ISO-1` on
`GAS-L2` is locked and verified by iris, so the plant room is marked locked
out. Permit `GAS-1` (gas-line work, alice, needing `GAS-L2` isolated) joined
`ISO-1` before it was issued, and is active in the
level 2 plant room for 11 hours from seeding; gary tested the plant room's air
(a pass) before it was issued. Gary also tested the level 3 roof access (a
pass), and permit `CSE-1` (confined-space entry, alice) is active there on that
evidence. Gary's test of the level 1 plant room failed (flammable gas
14 % LEL), so its air is unsafe: the map marks it with a gas symbol and wavy
lines. Pick "Hot work" on the map: the plant room, the rest of level 2 and
level 1 are red ("flammable-atmosphere from permit:GAS-1 reaches the requested
work"; in the level 1 plant room also "Unsafe air: Flammable gas 14 % LEL in
Level 1 plant room (test GT-3)"); the level 3 roof access is "Allowed with
controls" (hot work beside CSE-1 needs a gas test). A pass counts for 120
minutes: about two hours after seeding the site clock suspends CSE-1 ("control
expired: gas-test") until gary tests the roof access again and ivan resumes it.
After 11 hours GAS-1 expires; drop the database and re-run to reset.

A walk-through: as alice create a hot-work permit in the level 3 roof access
and request it (each signed step shows the statement before asking for the
password); as bob approve it; as ivan issue it. Open the same permit in a
second window to watch it change live. As bob, close an area (Areas, "Close an area")
to turn its spaces red. As olga, override a hot-work permit
blocked by the gas-line work; the overrides report (bob, root) lists it.

An isolation walk-through: as iris open Isolations, plan `ISO-2` over LV board
2, lock Breaker 2.4 and Breaker 2.5 (one signature each) and verify it; the
office, plant room and roof access are now marked locked out on the map. As
alice create an electrical-work permit needing LV board 2 isolated (the form
suggests the systems serving the chosen space) and request it; as bob approve
it. As ivan the permit says Issue will be refused: nothing is joined. As alice
join `ISO-2` from the permit's Isolation card; ivan can now issue it. As anyone
(fiona on a phone, say) open Check here, pick the roof access, and "Report lost
isolation" `ISO-2`: the electrical permit is suspended by the system and cannot
be resumed until it leaves `ISO-2` and joins a fresh verified isolation.

A gas walk-through: as gary open Gas tests: the level 1 plant room's air is
unsafe, the plant room and roof access are clear. As alice create a
confined-space entry in the level 3 roof access and request it; as bob approve
it. As fiona on a phone open Check here, pick the roof access and "Report gas"
in the "Air here" card (say hydrogen sulphide): the roof access is now unsafe
on the map, CSE-1 is suspended by the system, and as ivan the new permit says
Issue will be refused until a passing gas test covers the roof access. As gary
record a gas test of the roof access with every reading within limits (type
14 for flammable gas first to see it flagged); the roof access is clear again
and ivan can issue the permit (and resume CSE-1). To clear the level 1 plant
room, gary records a passing test there.

A training walk-through: as cara open People: fiona's fire watch has expired,
so her role can't be used. Withdraw gary's gas testing ("Withdraw training" on
his record, a reason, the signature): his gas-tester role now can't be used. As
gary record a passing gas test: the signing dialog says it is refused, "Your
gas testing training was withdrawn on ...", and that it is needed for the gas
tester role (a failing test or a gas report would still be recorded). As cara
record gary's gas testing again with "Record training" (the last day it counts
fills in from the course); gary's pass now goes through. A permit holder
without hot work training (create a hot-work permit with ivan as holder, say)
cannot even request it.

## Demo build

The same app on recorded sample data, for GitHub Pages
(https://azarcore.github.io/permo/): no server, no database, nothing saved.

```sh
pnpm -C web build:demo             # web/dist-demo, served under /permo/
scripts/e2e-demo.sh                # build it, serve it, run web/e2e/demo.spec.ts
scripts/e2e-demo.sh --screenshots  # refresh the README's docs/screenshots/
scripts/publish-demo.sh --dry-run  # build it and show what would go to gh-pages
```

`VITE_PERMO_DEMO=1` switches the API client to `web/src/demo/adapter.ts`, which
answers reads from `web/public/demo/recordings.json`. The normal build carries
none of it. Sign-in lists the seed's people; every password is `demo`. Check
here answers from the recordings. Every other write, signing included, ends
in "This is a demo — nothing is saved". The live stream is never opened. Times
are shifted by the gap between the recording and now, so expiries keep their
order. Verdicts are shown as recorded, never recomputed. A read the recordings
lack shows "This is not in the demo data".

`node scripts/record-demo.mjs` re-records the file. It uses a throwaway
database (`permo_record_<random>`) and a free port, runs the demo seed, signs
in as each person and saves every read the app makes, plus Check here for
every space and work type. A read the server refuses one person (403) or does
not have for them (404) is logged and left out; any other failure stops it.
Commit the new file.

`scripts/publish-demo.sh` builds the demo, copies `index.html` to `404.html` (so
a deep link reloaded on Pages loads the app) and pushes the build to the
`gh-pages` branch of `origin`. It refuses uncommitted changes and any origin
other than `github.com/azarcore/permo`. `--dry-run` needs no remote and
pushes nothing.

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

All user-facing strings live in `web/src/copy.ts`; design tokens in
`web/src/index.css` and the safety colours in `web/src/theme.css` (only for
verdicts and the emergency override; see the guard above).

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
shows the plant room red with the server's reasons behind Details (SR-WEB-002), a full permit
life with signing, a second window updating live, check here on a phone
viewport (no horizontal scroll, 44 px targets, and the phone Overview with its hero
headline, no sideways scroll and 44 px targets at 375 px), a concurrent transition shown
as a recorded refusal, closing an area, a refused live feed greying the map
(the stream is refused and the page reloaded, so it never connects; a live
connection cut mid-session, a stale feed and a resync are covered by the
Vitest tests in `web/src/live/LiveProvider.test.tsx`, SR-WEB-001), an
emergency override with its countdown and report, every streamed event body
matching its type, an axe scan (no serious or critical WCAG 2.1 AA violations)
of sign-in, the Overview, the map (plans and 3D), the permits workspace, permit
detail, check here and the site picker, the 3D view loading and keeping its selection when switching
back to Plans, the phone check showing "No." (on screen without scrolling,
above the tab bar, also in the locked-out plant room), an isolation flow (it
leaves LV board 2 locked out): iris plans, locks point by point and
verifies `ISO-2` over LV board 2 on the Isolations screen (axe-scanned too),
the issuer sees the isolation gate line on an electrical permit until its
holder joins `ISO-2`, Issue then goes through, the map names and marks the
office locked out, and fiona on a phone reports `ISO-2` lost from check here,
which suspends the permit by the system; checking work there afterwards still
shows the verdict on screen first. It starts by asserting LV board 2 is not
yet locked out, so a reorder fails loudly. Then a gas flow (after the
isolation flow, whose labels assume no unsafe air at the roof access): the map
names and marks the seed's unsafe air in the level 1 plant room (still
"Allowed" for general maintenance: never a verdict colour), gary's Gas tests
screen lists every room's air (axe-scanned too), fiona on a phone checks
confined-space entry at the roof access (the verdict on screen above the tab
bar, the "Air here" card below it), reports hydrogen sulphide from "Air here"
(the roof access turns unsafe and CSE-1 is suspended by the system), the
issuer sees the gas gate line on a second confined-space entry, gary records
a test on the Gas tests screen (an out-of-limit flammable gas reading flagged
before signing, then corrected), the pass clears the roof access and Issue
goes through. The seed's isolation also shows in the first test (the plant
room is "Not allowed, locked out"), and its unsafe air in closing an area (the
level 1 plant room is "Not allowed, unsafe air" while closed). The emergency
override test overrides hot work on level 3 above the plant room: blocked by
GAS-1, out of reach of the unsafe air (which no override covers). Every flow
runs under the pack's training requirements, on the seed's training; fiona's
fire watch has expired, and the gas flow first asserts her role can't be used
before she reports gas (and the isolation flow has her report a lost
isolation). Last, a training flow: cara's People screen (axe-scanned) shows
fiona's expired fire watch and the course missing for her role; cara withdraws
gary's gas testing there; gary's passing test is refused, the dialog naming
the course in plain words ("Your gas testing training was withdrawn on ...",
"Needed for the gas tester role."); cara records his renewed training with
"Record training" and his pass goes through.

The last test is help: fiona's confirmation of a fire watch is refused for her
expired course (the server never offers her that button, so the one thing the
test fakes is the permit view that shows it; the refusal is the real server's),
"Why?" opens the help sheet with her expired fire watch in its lines and the
training answer, Escape closes only the sheet (the refusal stays and focus is
back on "Why?"), "Open in Help" goes to the full answer; searching "unsafe
floor" opens that article; the sheet and the Help screen are axe-scanned at
desktop width and at 375 px.

## Screenshots

`docs/web-ui/screenshots/` holds desktop and phone screenshots of each main
screen for review, plus `map-3d-desktop.png` (the 3D view),
`permits-workspace-desktop.png` (the three-column permits workspace),
`overview-desktop.png` and `overview-phone.png` (the hero, mini-map and
activity),
`me-phone.png`, `isolations-desktop.png` (the Isolations screen as an
isolation authority, with ISO-1 and a verified ISO-2 over LV board 2) and
`map-3d-isolations.png` (the 3D cutaway with the spaces LV board 2 and the gas
supply serve marked locked out), `gas-desktop.png` (the Gas tests screen as a
gas tester, with the seed's two passes and the failed test of the level 1 plant
room) and `map-3d-unsafe-air.png` (the 3D cutaway on the hot work question, the
level 1 plant room selected and marked unsafe air) and `people-desktop.png`
(the People screen as the competency assessor, with the seed's training,
fiona's expired fire watch and the Record training form) (`scripts/e2e.sh
--screenshots` refreshes them).
