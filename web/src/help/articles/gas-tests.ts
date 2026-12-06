// Restates: gas tests design §5.2 (tests, pass/fail/incomplete), §5.3
// (permits and the gas-test control), §5.4 (unsafe air and re-checks);
// competency design §5.4 (floor markings); SR-GAS-001 (the control holds
// only while every room of the work has a valid pass; work outside the
// mapped rooms is never covered; not confirmed by signature), SR-GAS-002
// (unsafe air: sensitive work nearby not allowed, active work suspended),
// SR-GAS-003 (only a complete pass clears, every hazard at once; nothing
// clears with time), SR-GAS-004 (reporting gas and failing or incomplete
// tests are never refused; signed), SR-GAS-005 (pass only with every gas
// read and in limits), SR-GAS-006 (an override never covers gas or unsafe
// air), SR-GAS-008 (a report on a level or the site marks every room under
// it), SR-GAS-009 (a pass running out suspends the work relying on it),
// SR-GAS-013 (floor markings clear only with a pass of that floor; a floor
// pass is never evidence for a permit), SR-CMP-001/003 (a passing test needs
// current gas testing training; a failing or incomplete one does not),
// SR-CMP-004 (the admin stands in for the gas tester); docs/operations.md
// "Gas tests" through "Clearing unsafe air"; book.rs `is_valid` (cancel
// only from draft or approved; reject from requested; suspended work expires
// and is closed); docs/web-ui.md "Gas tests",
// "Unsafe-air marking on the map", "Floor markings".

import type { Article } from "../model";

export const gasTests: Article = {
  id: "gas-tests",
  kind: "guide",
  title: "Gas tests and unsafe air",
  summary: "Recording a gas test, reporting gas, unsafe rooms and floors, and how a space is cleared",
  keywords: ["gas", "gas test", "air", "atmosphere", "unsafe air", "unsafe floor", "floor marking", "report gas", "pass", "fail", "incomplete", "clear until", "reading", "instrument", "oxygen", "flammable", "toxic", "lel", "confined space"],
  audience: ["gas-tester", "site-admin"],
  screens: ["gas"],
  body: [
    {
      kind: "p",
      text: "Gas tests lists every room with its air: never tested, clear until a time, test expired, or unsafe air with the gases and since when. Below are the tests, newest first, the reports of gas, and each gas with its safe limits. Rooms with unsafe air are marked on the map with a gas symbol and wavy lines.",
    },
    {
      kind: "steps",
      items: [
        "Choose Record gas test.",
        "Pick the room, or a floor where the site's rules mark floors, and enter the instrument you used.",
        "Enter a reading for every gas. A gas left empty counts as not read.",
        "Sign. Permo works out the result against the limits and records it with the time and an id.",
      ],
    },
    {
      kind: "p",
      text: "A pass needs every gas read and every reading within its limits. The room is then clear until the time shown, set by the site's rules; after that the pass stops counting. A fail, any reading outside its limits, makes the room's air unsafe at once. An incomplete test, a gas not read and nothing failed, changes nothing: it does not clear a room and does not count for a permit. Test every gas.",
    },
    {
      kind: "p",
      text: "Anyone with a role at the site who smells, sees or measures gas should report it, from Gas tests or from Check here: where, which gases, and what was noticed. Reporting gas and recording a failing or incomplete test never need current training and are never refused, but they are signed. A report can name a whole level or the site: every room under it becomes unsafe, and under some site rules the floor itself is marked too, so corridors and open floor are covered.",
    },
    {
      kind: "p",
      text: "Unsafe air can reach beyond its room, as far as the site's rules set for each hazard. Within that reach, new work sensitive to it is not allowed, and active work sensitive to it is suspended by the system. Work that is not sensitive to that gas can still be allowed beside it.",
    },
    {
      kind: "steps",
      items: [
        "Make the room safe: stop the source and ventilate.",
        "A gas tester records a complete passing test of that room. It clears every hazard in the room at once, including those from other people's reports.",
        "Suspended work stays suspended until an issuer resumes it.",
      ],
    },
    {
      kind: "p",
      text: "Unsafe air never clears with time, and closing or reopening an area does not touch it. A floor marking clears only with a passing test of that same floor or site; each room's own pass leaves it marked. Until the floor passes, sensitive work anywhere on it stays not allowed, even in a room whose own test passed.",
    },
    {
      kind: "p",
      text: "Some work needs a gas test before it can be issued, such as a confined space entry. Every room the work overlaps needs a pass that still counts. The permit lists the rooms covered and the rooms not covered. When a pass runs out, work relying on it is suspended, so plan retests before then. A floor pass never counts for a permit. Work drawn partly outside the mapped rooms can never be covered. Create a new permit drawn inside the rooms, and end the old one: cancel it if it is a draft or approved, or ask an area authority to reject it if it is requested. If it had already started, it is suspended, can't be resumed, and expires when its time ends. An area authority must still close it, and until then it keeps blocking its space.",
    },
    {
      kind: "note",
      text: "An emergency override never covers unsafe air or a missing gas test. Only a passing test clears the air.",
    },
    {
      kind: "who",
      roles: ["gas-tester", "site-admin"],
      text: "Record gas tests. A passing test needs current gas testing training, the admin's included; a failing or incomplete one does not.",
    },
    { kind: "links", articles: ["check-here", "running-work", "approving-and-issuing"] },
  ],
};
