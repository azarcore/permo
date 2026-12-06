// Restates: isolations design §5.1 (systems and points; no partial
// isolation), §5.2 (certificate lifecycle), §5.3 (permits join); SR-ISO-001
// (Issue, Resume and the override need every isolated system under a
// verified, joined certificate), SR-ISO-002 (a lost report suspends joined
// work; Resume refused while joined to a lost certificate), SR-ISO-003 (live
// work is not allowed from the first locked point, through verified and
// while lost), SR-ISO-004 (remove refused while a permit is joined; closed,
// cancelled or rejected permits leave; expired ones keep their joins),
// SR-ISO-005 (anyone with a role may report lost; never refused; signed),
// SR-ISO-006 (types that require an isolated system), SR-ISO-009 (an
// override never covers live work on a locked-out system), SR-CMP-002/003
// (isolation steps need current training; leaving and reporting lost never
// do), SR-CMP-004 (the admin stands in for the isolation authority);
// docs/operations.md "Isolations", "The certificate lifecycle", "A lost
// isolation"; docs/web-ui.md "Isolations".

import type { Article } from "../model";

export const isolations: Article = {
  id: "isolations",
  kind: "guide",
  title: "Isolations",
  summary: "Systems, planning, locking and verifying an isolation, joining and leaving it, removing it, and lost isolations",
  keywords: ["isolation", "lockout", "tagout", "loto", "lock", "verify", "join", "leave", "remove", "system", "point", "certificate", "lost isolation", "dead", "live", "breaker", "valve"],
  audience: ["isolation-authority", "site-admin", "requester", "area-authority"],
  screens: ["isolations"],
  body: [
    {
      kind: "p",
      text: "A system is something that can be locked out, such as an electrical board or a gas supply. Each has isolation points: the breakers or valves that must all be locked for it to be dead. An isolation is the record that locks a system's points; Isolations lists both, with who did each step.",
    },
    {
      kind: "steps",
      items: [
        "Plan: an isolation authority plans an isolation with an id and the systems to lock out. It starts as a draft.",
        "Lock: lock each point, one signed step per point. From the first locked point, work that needs the system live is not allowed. When every point is locked, the isolation is applied.",
        "Verify: test that the system is dead, then verify the isolation. The person who locked it may verify it.",
        "Join: the permit holder joins the permit to the verified isolation before the permit is issued. Several permits can join one isolation.",
        "Leave: when the work is complete, the permit leaves the isolation. Closing, cancelling or rejecting a permit leaves its isolations by itself.",
        "Remove: once no permit is joined, the isolation authority removes it and the system may go back into service.",
      ],
    },
    {
      kind: "p",
      text: "Issue and Resume are refused until every system the work needs isolated is under a verified isolation the permit has joined. A permit can leave before its work starts or once the work is complete, but not while it is under way. An expired permit keeps its isolations until it is closed: the crew may still be on the equipment.",
    },
    {
      kind: "p",
      text: "Report a lost isolation when it can no longer be relied on: a lock or tag missing, a breaker found closed, a valve found open. Anyone with a role at the site can report it, from the isolation or from Check here, with or without current training. The report is never refused, but it is signed. Every active permit joined to it is suspended by the system, and the systems stay locked out because their state is now unknown.",
    },
    {
      kind: "steps",
      items: [
        "Make the plant safe on site, then plan, lock and verify a fresh isolation over the same systems.",
        "Each suspended permit leaves the lost isolation and joins the fresh one. Resume is refused while a permit is still joined to a lost isolation.",
        "Once no permit is joined to it, remove the lost isolation.",
      ],
    },
    {
      kind: "note",
      text: "An emergency override never covers a missing isolation, and never covers live work on a locked-out system. Permo only knows what people sign: it can't notice a lost isolation by itself, and work that never named the system is not suspended.",
    },
    {
      kind: "who",
      roles: ["isolation-authority", "site-admin"],
      text: "Define systems and plan, lock, verify and remove isolations. Where the role needs a course, it must be current, the admin's included.",
    },
    {
      kind: "who",
      roles: ["area-authority"],
      text: "Take another person's permit off an isolation. The holder can do it for their own permit.",
    },
    { kind: "links", articles: ["approving-and-issuing", "running-work", "check-here"] },
  ],
};
