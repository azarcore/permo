// Restates: platform design §9 permit lifecycle (Draft → request →
// Requested), §15.2 (conditional answers attach controls at approval);
// SR-PMT-001 (the request role), SR-PMT-003 (requests alone do not reserve
// space; the first approval wins), SR-ISO-006 (a type marked
// isolation = "required" needs a system isolated), SR-GAS-007 (a type marked
// gas_test = "required" carries a gas-test control from creation),
// SR-GAS-001 (work outside the mapped rooms is never covered by a gas test),
// SR-CMP-005 (holder training at Request); docs/operations.md "Defining
// systems" (naming systems on the permit); web/src/copy.ts copy.create.

import type { Article } from "../model";

export const requestingAPermit: Article = {
  id: "requesting-a-permit",
  kind: "guide",
  title: "Requesting a permit",
  summary: "Creating a permit: the work type, where and when, the systems, and sending the request",
  keywords: ["new permit", "create", "request", "apply", "draft", "work type", "volume", "space", "box", "window", "systems", "holder", "controls"],
  audience: ["requester"],
  screens: ["permits"],
  body: [
    {
      kind: "p",
      text: "Permits lists this site's permits: open, closed or all. Pick one to see its progress, details and the steps waiting on you. Before you plan work, the Map tells you whether it is allowed there at that time.",
    },
    {
      kind: "steps",
      items: [
        "Open Permits and choose New permit.",
        "Pick the permit type. Its id is suggested for you; you can change it.",
        "Choose the holder: the person in charge of the work. It is you unless you pick someone else.",
        "Say where: pick a space, or enter a box in metres.",
        "Say when: a start and an end. The permit type sets the longest time allowed.",
        "Name each system the work needs isolated (made dead) or live (kept on). Systems that serve the chosen space come first.",
        "Choose Create permit. This makes a draft. It is recorded in the site log, but not signed.",
        "On the draft, choose Request and sign. The permit now waits for an area authority.",
      ],
    },
    {
      kind: "p",
      text: "Some permit types need at least one system isolated before they can be requested. Some need the holder's training to be current, and the request is refused until it is. Some, such as confined space entry, need a passing gas test of every room of the work before they can be issued, so draw the work inside the mapped rooms: no gas test can cover work outside them.",
    },
    {
      kind: "p",
      text: "You don't choose the controls. If the safety check answers \"allowed with controls\", the controls it needs, such as a fire watch, are added to the permit when it is approved. They must be confirmed before the work can start.",
    },
    {
      kind: "note",
      text: "A request does not hold the space for you. If two requested permits clash, the first one approved goes ahead and approving the other is refused. A draft you no longer need can be cancelled.",
    },
    {
      kind: "who",
      roles: ["requester"],
      text: "Request a permit.",
    },
    { kind: "links", articles: ["approving-and-issuing", "signing", "isolations"] },
  ],
};
