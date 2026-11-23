# Permo Web UI on shadcn/ui

**Status:** approved by the owner on 2026-11-23 ("ok"). **Builds on:** `2026-11-23-permo-ui-redesign-design.md` (the screens, flows, wording and safety rules) and its parent, `2026-11-22-permo-web-ui-design.md` (the anti-goals). Both still bind, except where this document changes the look.

## 1. Intent

The owner saw the plan-sheets redesign and still disliked the look. They asked which UI library the app uses; the answer was "none, hand-written CSS". They then chose shadcn/ui so the app looks like a polished modern product.

Success: the owner looks at the rebuilt map and says it looks right, before the rest is converted.

## 2. Goals

1. Rebuild every screen's visual layer from shadcn/ui components and take on shadcn's own look:
   - Components: Button, Card, Badge, Tabs, ToggleGroup, Select, Popover, Dialog, Sheet, Table, Tooltip, Separator, Input, Label, RadioGroup, Checkbox, Collapsible.
   - Look: the neutral base colour, the "new-york" style and the default radius.
   - Font: Inter, replacing Archivo.
   - Indigo goes. The action colour is blue `#2563EB` (see §2a).
2. Keep the screens, flows and wording approved in the 2026-11-23 design:
   - the "Can I do … ?" question bar;
   - plan sheets with a Plans|3D switch;
   - the answer panel in plain words;
   - the permit as a tag with its step bar and "Waiting on";
   - the phone check with its big word;
   - the bottom tab bar and Me;
   - the Areas screen.
3. Fix the open review finding first. The step bar must never mark a step done that the permit didn't pass:
   - Approved is done only when `approved === true`.
   - Active is done for a state on the Closed step (`closed`, `expired`, `rejected`, `cancelled`) only when the permit is known to have been active: a recorded outcome in its history left it `active`, `active_overridden`, `suspended`, `suspended_system` or `awaiting_close`, or it is unapproved and closed or expired (the server only gets it there by an override). The server's clock also expires approved permits that were never issued, and an expired permit can be closed, so `expired` or `closed` alone is not proof. `awaiting_close` is still on the Active step.
   - `rejected` and `cancelled` mark only the steps they reached.
4. Owner checkpoint: after the frame and the map screen are converted, stop and show the owner before converting the rest.

## 2a. Layout from the owner's reference (2026-11-24)

The owner shared a reference screenshot: a SaaS work tool with a left sidebar, a top bar, page headers with actions, number cards, and a three-column queue / detail / context area. They asked for that "or even better". They chose a **blue** accent: amber is out, because in Permo amber means "allowed with controls".

1. **Accent.**
   - `--primary` is `#2563EB` with white text, and `--ring` is the same blue.
   - Blue is the brand and action colour: buttons, the active navigation item, links and focus.
   - The brand mark is a blue rounded square with "P".
   - Blue is never used for a verdict.
2. **App shell** (every site screen):
   - **Left sidebar, 240 px:**
     - Top: the brand mark, "Permo", and the site name with a "Switch site" link when there is more than one site.
     - A "Workspace" section with lucide icons: Overview, Map, Permits (with the open count), Check here, and Overrides and Areas for safety managers only.
     - The active item has a soft blue background and blue text.
   - **Top bar:**
     - a breadcrumb (site / section / item, e.g. "demo / Permits / GAS-1");
     - a search box, "Find a permit or room", that filters the loaded permits and spaces and opens the chosen one;
     - the live status pill;
     - an avatar with initials that opens a menu with the user's name, roles and Sign out.
   - **Under 768 px:**
     - the sidebar becomes a Sheet opened from a menu button in the top bar;
     - the bottom tab bar stays (Map, Check here, Permits, Me);
     - search sits behind an icon.
3. **Page header** on every screen: title, one-line subtitle, and the actions on the right (e.g. "New permit").
4. **Overview** is the new site home (`/sites/:site` opens it):
   - Number cards: Open permits, Waiting on you (permits whose `allowed_transitions` or `can_confirm` is non-empty: a control to confirm waits on you too; one predicate, shared with the permit's "Waiting on" line), Active overrides (permits with an override in effect), and Closed areas (rows of `/areas` whose window covers now).
   - Below the cards: a "Waiting on you" list (permit rows linking to the permit) and an "Active overrides" list with countdowns.
   - These counts are display counts of server data, not verdicts.
5. **Permits** is three columns at `/permits` and `/permits/:id`:
   - Left: the queue, with Open, Closed and All tabs; each row shows id, title and state, and the selected row is highlighted.
   - Middle: the permit tag, step bar, where and when, controls and history.
   - Right: the context column, holding "Waiting on" with the actions, "Right now in this room", the override block and countdown, and the pending handover.
   - With nothing selected, the middle shows "Pick a permit".
   - On a phone: the list, then the permit as its own page.
6. **Map** is three columns:
   - the page header is the "Can I do … ?" question with the Plans|3D switch and level filter as header actions;
   - left: the space list;
   - middle: plans or 3D;
   - right: the answer panel.
   - On a phone, a single column, as today.
7. Everything else (check here, dialogs, sign in, site picker, areas, overrides report) uses the same shell, page header and Cards.

## 2b. Visual direction "Soft product" (owner's choice, 2026-11-24)

The owner found the merged result too generic ("looks like an example Bootstrap page"). They were shown three directions (`docs/web-ui/directions-mockup.html`) and chose **3, Soft product**. It applies to every screen. The layout from §2a stays, and so do the safety rules.

1. **Type.**
   - Plus Jakarta Sans, self-hosted through `@fontsource-variable/plus-jakarta-sans`, replaces Inter.
   - Headings use weight 800 with tight tracking (−0.02em); body text uses 500 and 600.
   - Ids keep a monospace face.
2. **Colours and surfaces.**

   | Element | Value |
   |---|---|
   | Page background | `#F6F7FB` |
   | Main canvas | white, radius 24, soft shadow `0 1px 2px rgba(20,23,43,.05), 0 10px 40px rgba(20,23,43,.06)` |
   | Tiles | `#F7F8FC` |
   | Hairlines | `#EDEEF5` |
   | Text | `#14172B` |
   | Muted text | `#5B6078` |
   | Accent | blue `#2563EB` (unchanged) |
   | Primary buttons | blue, with shadow `0 6px 16px rgba(37,99,235,.3)` |
   | Secondary buttons | white |

   - Radii: 12 for controls, 18 for cards and tiles, 24 for the canvas.
   - Verdict colours are unchanged and still used only for verdicts and the emergency override.
3. **Shell.**
   - The sidebar sits on the page background, with no border.
   - Navigation items are rounded (12), each with a 28 px icon tile (radius 9, `#ECEEF6`).
   - The active item becomes a white card with a soft shadow, and its icon tile turns blue with a white icon.
   - The Permits count is a blue pill.
   - At the bottom of the sidebar, a site card shows the site name and its "N levels · N spaces".
   - The page content sits on the white canvas, inset 20 px from the top, right and bottom. The top bar (search, live status, avatar with name and role) lives inside the canvas.
   - On a phone the canvas is full-bleed, with the radius dropped.
4. **Overview.**
   - **Hero band** with a soft gradient (`#EEF4FF → #F5F0FF → #FFF6EE`, 120°, radius 20):
     - the date;
     - a one-sentence headline built from server data, for example "Two permits are waiting for your approval." or "Nothing is waiting on you.";
     - a one-sentence summary of the map for the site's default work type, for example "Right now, hot work is allowed in 1 of 5 spaces." It counts the server's green and conditional verdicts and says "The map is not current." when the data isn't current;
     - the buttons "Review permits" (primary) and "Open the map".
   - **Mini-map.** On the right of the hero, a card holding an isometric SVG of the levels, pulled apart. It is drawn from `planSheets` with rooms in verdict fills and permits in blue, follows the same greying rules as the map, and opens the map when clicked. It is not three.js; it is plain SVG in the main bundle.
   - **Stat tiles:** four tiles, with "Waiting on you" filled blue.
   - **Two cards:**
     - "Waiting on you": rows with an id pill, title, requester and window, and a dark "Review" button that opens the permit. Signing still happens on the permit.
     - "Today on site": the latest 6 site-log events in plain words, each with an avatar of the actor's initials. Avatar colours are drawn from a fixed non-safety palette (violet, sky, indigo, fuchsia, slate) by actor.
5. **Every other screen** takes the same type, surfaces, radii, pills and buttons: the map, permits, check here, dialogs, sign in, the site picker, areas, the overrides report and Me.

## 3. Non-goals

- No change to data, live updates, signing, permissions or any server code.
- No new features beyond the Overview page and the search box from §2a, and no dark mode.

## 4. Anti-goals (unchanged)

- Unknown is never green.
- The UI never decides.
- Safety colours (green, amber, red) appear only for verdicts and the emergency override.
- The statement is shown before the password.
- No raw ids except permit and area ids.
- three.js only in the lazy 3D chunk.
- The strict CSP stays.

## 5. Constraints

- **Tailwind CSS v4** with `@tailwindcss/vite`. It compiles to a static stylesheet served by Permo, so there are no external requests. The CSP `style-src 'self' 'unsafe-inline'` already allows what Radix needs.
- **Component sources:**
  - shadcn/ui components are copied into `web/src/components/ui/`. They are project source we own, using the official shadcn CLI or written from its registry source.
  - Dependencies: `class-variance-authority`, `clsx`, `tailwind-merge`, `lucide-react`, and the `@radix-ui/*` packages the components need.
  - Font: `@fontsource-variable/inter`, replacing `@fontsource-variable/archivo`.
- **Theme tokens:**
  - shadcn's CSS variables (`--background`, `--foreground`, `--primary`, `--muted`, `--border`, `--ring`, …) are defined in one stylesheet.
  - The verdict tokens are kept as extra variables and Tailwind colours, with values unchanged from the 2026-11-23 design: `--ok #1E7A4C`, `--ok-bg #E3F2EA`, `--ctl #A35F00`, `--ctl-bg #FBEFD9`, `--no #B0281F`, `--no-bg #FBE5E2`, `--unk #7D8790`, `--unk-bg #ECEEF0`.
  - The plan SVG and the 3D palette keep reading CSS variables.
- **Safety-colour guard:**
  - The existing theme guard checks CSS selectors. With Tailwind utilities, colour also lives in JSX class names.
  - The guard becomes two checks:
    1. The stylesheet: safety variables are used only under verdict, override, emergency or room selectors.
    2. The source: Tailwind classes that use a safety colour (`*-verdict-*`, `*-emergency*`) appear only in an allow-listed set of files, namely the verdict, room, answer, phone-verdict, override and countdown components and the 3D legend.
- **During conversion:** `theme.css` shrinks as screens move over, and screens not yet converted may look off on the branch until their task. When all screens are converted, nothing of the old stylesheet remains except the plan-SVG and 3D rules that Tailwind can't express.

## 6. Approaches

- **shadcn/ui (chosen by the owner).** It gives a modern look, the component code is ours to shape, and it builds on the Radix we already use.
- **Mantine.** Fastest to look finished, but we'd adopt its look. Not chosen.
- **MUI.** The Material look. Not chosen.

## 7. Testing

- Every existing behaviour test still passes. Selectors and markup-dependent assertions may change; behaviour may not.
- The 12 e2e tests pass with the axe scan clean.
- Screenshots are regenerated.
- New tests: the step-bar fix (`closed`, `expired`, `rejected` and `cancelled`, each with `approved: false` and with `approved: true`), and the source half of the safety-colour guard.

## 8. Left to the builder

- Exact component composition.
- Which shadcn primitives wrap which existing elements.
- Spacing within shadcn's scale.
- Icon choice (lucide).
- How the CLI is invoked.
