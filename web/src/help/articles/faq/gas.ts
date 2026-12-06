// FAQ: unsafe floor markings.
// Restates: SR-GAS-013 / competency design §5.4 (under a pack that marks
// floors, a gas report on a level or the site also marks that space's own
// shape unsafe, covering open floor and corridors; only a complete pass of
// that same space clears it; the rooms' passes leave it marked; a floor
// pass is never evidence for a permit; the gas test form offers floors),
// SR-GAS-008 (a report on a level or the site marks every room beneath it,
// each cleared only by its own pass), SR-GAS-002 (unsafe air reds sensitive
// work within reach), SR-GAS-003 (only a complete pass clears),
// SR-CMP-001/004 (a passing test needs current gas testing training, the
// admin's included); gas tests design §5.2; docs/web-ui.md "Floor
// markings".

import type { Article } from "../../model";
import { ARole } from "./words";

export const unsafeFloor: Article = {
  id: "unsafe-floor",
  kind: "faq",
  title: "What does an unsafe floor mean, and why is my room red when its test passed?",
  summary: "A gas report on a whole floor marks the floor itself; rooms on it stay red until the floor is tested clear",
  keywords: ["unsafe floor", "floor marking", "floor", "level", "room passed", "still red", "corridor", "gas report", "whole floor"],
  audience: "everyone",
  body: [
    {
      kind: "p",
      text: "Where the site's rules mark floors, a report of gas on a whole floor marks the floor itself as unsafe, not only its rooms. That covers corridors and open floor that no room covers. A report on the whole site marks the site in the same way.",
    },
    {
      kind: "p",
      text: "Every room on that floor is marked unsafe too, and each room's own passing test clears only that room. The floor's own marking stays, and it covers the rooms on it, so work sensitive to that gas stays red in them until the floor is tested clear.",
    },
    {
      kind: "steps",
      items: [
        "Make the floor safe: find and stop the source, and ventilate.",
        (ctx) =>
          `${ARole(ctx, "gas-tester")} records a complete passing test of the floor itself; the gas test form offers floors on such sites. If the report named the whole site, the site is tested the same way.`,
        "Rooms still need their own passing tests as well.",
      ],
    },
    {
      kind: "note",
      text: "A floor's passing test never counts for a permit's gas test control: work that needs a gas test still needs a pass of each room it covers.",
    },
    {
      kind: "who",
      roles: ["gas-tester", "site-admin"],
      text: "Record gas tests. A passing test needs current gas testing training, the admin's included.",
    },
    { kind: "links", articles: ["gas-tests", "check-here"] },
  ],
};
