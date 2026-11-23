# Permo Web UI Redesign: Plan Sheets

**Status:** draft for approval. **Date:** 2026-11-23. **Replaces:** the look and screen layout of `2026-11-22-permo-web-ui-design.md` (§7.4 3D view, §7.6 look and feel). Everything else in that spec still holds, including its anti-goals.

## 1. Intent

The owner saw the working web app and didn't like it. The diagnosis: it reads as a developer's admin form rather than a site safety tool.
- There is no hierarchy: filter controls fill the top of the map, and a "close an area" form is attached below it.
- Engine wording is shown raw: `permit:GAS-1`, `conflicts.hazard`, `Box from (55, 0, 4)`.
- Every screen is the same stack of grey boxes.
- The 3D view, a small wireframe, doesn't read as a building.

The owner picked direction A, "plan sheets", from the mockup (kept at `docs/web-ui/redesign-mockup.html`):
- the map opens as a question;
- the building is drawn as stacked floor plans;
- answers are given in plain words;
- a permit reads like its paper tag;
- on a phone, the answer fills the screen.

Success: someone who has never seen Permo opens the demo and, without help, can tell the following within ten seconds:
- which rooms they can do hot work in right now;
- why the plant room is a no;
- on a permit, who has to act next.

## 2. Goals

1. **Question bar** on the map: "Can I do *[work type]* *[right now / at a time]*?". Both underlined words are pickers. "Until" sits inside the time picker and is off by default, which keeps today's open-ended behaviour (R9).
2. **Plan sheets.** Each level is a top-down floor plan. Levels are stacked top floor first on desktop; a phone shows one level at a time, with L1/L2/L3 tabs.
   - Each room is filled with its verdict style and printed with its name and answer.
   - Work under a permit and closed areas are outlined on the plan, labelled with their ids.
   - Each level shows its height, such as "+4.20 m", taken from the level's lowest point.
   - A metre scale bar.
   - Clicking or tapping a room selects it. Arrow keys move between rooms; the existing space list stays as the accessible list under the plans.
3. **Answer panel** for the selected room: where it is ("Level 2"), the room name, then a large verdict line ("No, not right now", "Yes, with controls", "Yes", or "Not current"). Below that:
   - the reasons in plain words (§6.3);
   - related permits, shown as cards with id, work type, holder and planned end;
   - the controls needed;
   - the time the server answered.
4. **3D is a full view, not an extra.** The owner said "we will support 3D as well".
   - The map has a "Plans | 3D" switch. Both views share the question bar, the selected room, the answer panel and the space list. Switching keeps the selection, and the last choice is remembered on that device.
   - Plans is the default; 3D is one click away on both desktop and phone.
   - The 3D view is rebuilt in the cutaway style of mockup B:
     - solid floor slabs, pulled apart so every level can be seen;
     - rooms as solid volumes filled with their verdict style, using the same patterns as the plans;
     - work under a permit as a dark block, and closed areas with a dashed outline;
     - level names and heights beside each slab.
   - It keeps orbit, zoom and tap-to-select, adds a "Reset view" button, and shows one level or all of them, like the plans.
   - It stays lazy-loaded (three.js out of the main bundle) and keeps today's greying rules.
5. **Permit screen as a tag:**
   - a header with the permit id block and a one-line title ("Hot work in the level 2 office");
   - a step bar: Requested, Approved, Active, Closed. Side states (blocked, overridden, suspended, expired, rejected, cancelled) appear as a mark on the step where they happen;
   - "Where", naming the rooms the volume overlaps (§6.4), with exact coordinates behind a disclosure;
   - "When", as text plus a day bar;
   - controls and history as a timeline.
   - A side panel, "Waiting on", says who acts next: "You, as area authority" when the server lists a transition this user can take, otherwise "Nothing for you to do on this permit" (the server's `allowed_transitions` is the only source; no other people's roles are guessed). It holds the action buttons (primary action first) and the server's current answer for the permit's room.
6. **Phone "Check here":** where you are, then a full-width verdict block with a one-word answer ("No.", "Yes.", "Yes, with controls.", "Not current"), one plain sentence of why, and the recorded-check note. Two large buttons: "Check again" and "Different work or place".
7. **Navigation:** a top bar on desktop (Map, Permits with an open count, Overrides when the role sees them, live status, the user's name). On a phone, a bottom tab bar: Map, Check here, Permits, Me.
8. **Every other screen gets the same restyle:** sign in, site picker, permit list, create permit, sign dialog, override dialog and countdown, overrides report, area controls. Area controls move from below the map into their own screen ("Areas"), reached from the map's toolbar by people whose roles allow them.
9. **Look:**
   - one typeface, Archivo (variable width), with narrow widths for labels and numbers and tabular figures;
   - drawing-sheet character: plan lines, level heights and a scale bar;
   - cool paper (#F2F4F5) and white sheets, dark-ink text (#18202B), and indigo (#3340A8) only for actions and links;
   - one corner radius scale (4 px controls, 10 px panels);
   - borders and hairlines instead of stacks of cards.

## 3. Non-goals

- No server changes beyond what §6 needs, and §6 needs none.
- No new features: same screens, same actions, same data.
- No dark mode in this pass.
- No grid bubbles (A, B, C…) on the plans, because the site model has no column grid. The mockup's were decoration.

## 4. Anti-goals (unchanged, restated because the redesign touches them all)

- **Unknown is never green.** A not-current room is grey with a dotted outline and is labelled "Not current". The big phone block turns grey with "Not current. Check again." The live, staleness and greying rules (R8, R15, R18, R19) are kept exactly; only their styling changes.
- **The UI never decides.** Plain-word reasons rephrase the server's reasons. They never add, drop or infer one, and the server's own message is always one click away (§6.3).
- **Safety colours only for verdicts and the emergency override.** Indigo is the action colour. Nothing else is red, amber or green.
- **Signing:** the statement is still shown before the password, and the hash sent is still that of the displayed statement.
- **Phone budget:** "check here" stays light. Archivo is self-hosted as one woff2 file of about 100 KB and loaded with `font-display: swap`. The 3D code stays out of the main bundle.

## 5. Constraints

- The CSP stays `default-src 'self'…`, so fonts are self-hosted (npm `@fontsource-variable/archivo`, OFL licence) and there are no external requests.
- React, Vite, TanStack Query and Radix stay; this is a restyle and re-layout, not a rewrite of data or live code.
  - `api/`, `live/`, `sign/useSignedAction`, `outcome/explain.ts` and `app/paths.ts` keep their behaviour.
  - Their tests must keep passing unchanged, except for wording assertions where the copy changes on purpose.
- The existing tests stay meaningful. Component tests and e2e selectors are updated to the new markup, and every behaviour they check today is still checked.

## 6. Design decisions

### 6.1 Approaches considered (for the map)
- **A. Plan sheets (chosen by the owner).** Flat floor plans stacked by level, with answers printed on rooms. Easiest to read and tap, the same on a phone one level at a time, and 3D stays one click away.
- **B. Cutaway model.** A 3D exploded building as the main view. Not chosen as the default: more striking, but harder to read and tap on a phone, where "check here" lives. It is kept as the second view (§2 item 4), because the owner wants 3D supported.
- **Keep today's layout and only restyle.** Rejected: the owner's dislike is as much about layout and wording as about colour.

### 6.2 Plan renderer
- Plain SVG in the main bundle; no three.js.
- Each space's shape is projected top-down:
  - box → rectangle;
  - prism → its polygon;
  - cylinder and sphere → circle;
  - union → its parts.
- A room belongs to the level that is its nearest ancestor with `level: true`. A level's own outline is its shape. Spaces under no level go on a sheet called "Other".
- Permit volumes and closed areas are drawn on every level whose height range they overlap. This is display geometry only, never a verdict.
- The sheet is scaled to fit the width, with the same scale for every level so sizes compare. Labels that don't fit inside a room move to a leader line, or are dropped, because the list under the plans always has every room.
- The verdict fills are the existing ones restyled: green solid, amber striped, red cross-hatched, grey dotted outline. A pattern always comes with the colour.

### 6.3 Plain-word reasons
A display-only phrase table keyed on the reason `code` family:
- `hazard:<tag>`;
- `matrix:forbidden` and `matrix:conditional`;
- `area-closed`;
- `control-missing:<kind>` and `control-expired:<kind>`;
- `constraint-failure:<id>`;
- the input errors.

Rules for the phrasing:
- **Related ids.** `related` ids are resolved to names from data already loaded: a permit's id, work type name and holder, or an area's label.
- **Grouping.** Hazard reasons about the same related permit are grouped into one line: "Gas-line work GAS-1 is under way here. Hazards: flammable atmosphere, ignition, sparks."
- **Unknown codes.** A code that isn't in the table shows the server's message unchanged.
- **Server wording.** Each reason has "Details" showing the server message and source, as today.
- **Count.** The number of server reasons behind a grouped line is never hidden; "3 reasons" is shown beside it.
- **Hazard names.** Tags are turned into words by replacing `-` with a space. A pack label is used if the catalog ever carries one.

### 6.4 Permit "Where"
- The rooms whose top-down shape overlaps the permit's volume, ordered by level and named "Level 2 office".
- If none overlap, it says "Outside any mapped room".
- Exact geometry sits behind "Exact volume".
- It is labelled "Overlaps", never "In", because it is computed for display and isn't a safety fact.

### 6.5 Waiting on
- From `allowed_transitions` (what this user can do now). If that is empty, it says "Nothing for you to do on this permit": no other people's roles are guessed (see §6.7 item 1).
- The "Right now in this room" answer on the permit uses the verdict map the client already holds for the permit's work type. It is shown with the same greying rules.

### 6.6 Copy
- Sentence case, plain verbs, and no raw ids except permit and area ids.
- Times are local, as "Today 02:42", with the date when it isn't today and 24-hour clock.
- Action names stay the same through a flow: the button "Approve" leads to the outcome "Approved".

### 6.7 Resolved from the builder check (my calls)

**1. Waiting on.**
- The server's `allowed_transitions` is the only source of "You, as …". When it is empty, the panel says "Nothing for you to do on this permit", with no guessing of other people's roles.
- The step bar is derived from the state name alone, as display only:
  - `draft` and `requested` → Requested;
  - `approved` and `approved_blocked` → Approved;
  - `active`, `active_overridden`, `suspended`, `suspended_system` and `awaiting_close` → Active;
  - `closed`, `expired`, `rejected` and `cancelled` → Closed.
  - A permit in an active-step state whose `approved` is false (overridden straight from requested) shows the Approved step as "skipped (override)", not done, with an "Approved: No" fact.
- These states also get a side mark: blocked, overridden, suspended, suspended by the system, closing, expired, rejected and cancelled.

**2. Phrases.** There is one server reason per hazard tag. They are grouped by related permit, and the count is shown.

| Code | Phrase |
|---|---|
| `hazard:*` | "*Work type* *ID* is under way here. Hazards: *tags*." |
| `matrix:forbidden` | "*Work type A* is never allowed near *work type B* (*ID*)." |
| `matrix:conditional` | "*Work type A* near *work type B* (*ID*) needs controls." |
| `area-closed` | "This area is closed: *label*." |
| `control-missing:k` | "Needs *k* confirmed." |
| `control-expired:k` | "*k* has expired. Confirm it again." |
| `constraint-failure:c` | "A site rule (*c*) is not met." |
| input errors | "Permo couldn't check this: *server message*." |

Anything else shows the server's message.

**3. Overlays.** Plans and 3D show the same permit volumes and closed areas as today's 3D view, using the same states and the same time rule. The question bar's time doesn't change them.

**4. Me (phone tab).** This is today's Account content (name, site, roles, switch site, sign out) at its existing route.

**5. Counts and visibility.**
- The Permits count covers permits that are not closed, rejected or cancelled. An expired permit still blocks until it is closed, so it counts. This matches the permit list's Open filter and the map.
- Who sees Overrides and Areas follows today's role check, which is already listed as a follow-up for a server flag.

**6. Odd spaces.**
- Spaces are drawn by depth, so children sit on top of parents and are selectable.
- A level is the sheet's frame. It is selected by clicking its title, and its verdict shows as a chip beside the title.
- A space with no shape appears only in the list.
- Arrow keys move through rooms in list order, and Enter selects.

**7. Permit title.**
- The pattern is "*Work type* in *first overlapped room*". When the volume overlaps more rooms it adds "and *N* more".
- With no overlapped room, the title is "*Work type*, permit *ID*".

**8. Bars.**
- The day bar spans the days the permit window covers, from midnight to midnight, with ticks at the window's start and end.
- The scale bar picks 1, 2, 5, 10 or 20 m, whichever comes closest to a fifth of the sheet width.

## 7. Testing
- Unit tests:
  - the projection, for each shape type and for unions;
  - level assignment;
  - the overlap used for "Where";
  - the phrase table: every code family, the unknown-code fallback, grouping, and the count staying visible.
- Component tests:
  - selecting a room on the plans, and keyboard movement between rooms;
  - the Plans/3D switch keeping the selected room, and the remembered choice (3D is mocked in unit tests; e2e checks that it loads and that tapping a room selects it);
  - an answer panel in each verdict, including "Not current";
  - the step bar for each permit state;
  - "Waiting on" in each of its three cases;
  - the phone check block when grey.
- The e2e suite (10 tests) is kept, with its selectors updated.
- The screenshot capture is re-run to refresh `docs/web-ui/screenshots/`.
- axe on the main screens.
- Owner review: screenshots of the restyled screens go to the owner before the final review task.

## 8. Left to the builder
- Component split, CSS organisation (plain CSS with tokens, as today), exact spacing and type scale.
- Leader-line layout for labels.
- Icon set: inline SVG with no new icon dependency.
- The exact narrow width used for labels.
- The design of the step-bar mark for side states.

## 9. Open for later
Dark mode, a column grid from site data, pack-supplied hazard labels and phrases, and per-pack illustrations.
