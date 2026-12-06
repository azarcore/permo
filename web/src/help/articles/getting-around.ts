// Restates: docs/web-ui.md "Layout" (shell, sidebar, top bar, Overview, Map,
// Permits, phone sheet and tab bar), "The Overview" (hero, "The map is not
// current."), "What the screens show" (map views, verdict labels, never colour
// alone); platform design (docs/design/2026-11-22-permo-platform-design.md
// §7.2/§7.3) verdict lattice Green < Conditional < Red; verdict labels in
// web/src/copy.ts (copy.verdict). Adds no safety rule.

import type { Article } from "../model";

export const gettingAround: Article = {
  id: "getting-around",
  kind: "guide",
  title: "Getting around",
  summary: "Sites, the Overview, the map and its colours, and the phone layout",
  keywords: ["navigate", "menu", "sidebar", "home", "colours", "colors", "green", "amber", "red", "grey", "phone", "mobile", "tab bar"],
  audience: "everyone",
  screens: ["sites", "overview", "map"],
  body: [
    {
      kind: "p",
      text: "After you sign in you pick a site. Everything you see afterwards is about that one site. If you work at more than one site, the link at the bottom of the menu takes you back to the list of sites.",
    },
    {
      kind: "p",
      text: "The menu on the left lists the main places: Overview, Map, Permits and Check here. Anyone with a role at the site also sees Isolations, Gas tests and People, and site admins and area authorities also see Overrides and Areas. The bar along the top shows where you are, a search for a permit or room, whether the live feed is working, and your account.",
    },
    {
      kind: "p",
      text: "The Overview is the home of a site. It says how many permits are waiting on you, summarises the map, and lists the permits that need you and the overrides in effect. If the data is not current, it says so instead of showing a count.",
    },
    {
      kind: "p",
      text: "The Map asks one question: can I do this work right now? Pick a work type and a time, then pick a room to see the answer and the reasons. Every room shows one of four answers.",
    },
    {
      kind: "steps",
      items: [
        "Allowed (green): nothing stops this work here.",
        "Allowed with controls (amber): you may go ahead once the listed controls are in place.",
        "Not allowed (red): not here, not for this time. The reasons say why, one line per cause.",
        "Not current (grey, dotted): Permo has no answer yet. Treat it as not allowed until it does.",
      ],
    },
    {
      kind: "note",
      text: "Colour is never the only sign. Each answer also has its own pattern and its words, so the map reads the same in black and white or with a colour-vision difference.",
    },
    {
      kind: "p",
      text: "On a phone the menu sits behind a menu button, and a bar along the bottom takes you to Map, Check here, Permits and Me. Check here tells you whether the place where you stand is clear for the work you are about to do.",
    },
  ],
};
