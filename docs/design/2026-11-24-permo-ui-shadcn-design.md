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
   - Indigo goes. shadcn's near-black `primary` becomes the action colour.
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
   - Active is done only for states reached through Active: `expired`, `awaiting_close`, `closed`.
   - `rejected` and `cancelled` mark only the steps they reached.
4. Owner checkpoint: after the frame and the map screen are converted, stop and show the owner before converting the rest.

## 3. Non-goals

- No change to data, live updates, signing, permissions or any server code.
- No new screens or features, and no dark mode.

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
