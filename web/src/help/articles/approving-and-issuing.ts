// Restates: platform design §9 permit lifecycle (Requested → approve →
// Approved → issue → Active; reject; an approved permit reserves its space),
// §15.2 (controls attached on a conditional approval, confirmed by the
// pack's role before issue; timed controls expire), §15.4 (an approved
// permit that turns red is blocked; issue fails until it clears);
// SR-PMT-001 (pack roles), SR-PMT-002/003 (a conflicting approval is
// Blocked and stays Requested), SR-PMT-004 (controls confirmed before
// issue, only by the confirming role), SR-ISO-001 (isolation gate at
// Issue), SR-GAS-001 (gas-test control satisfied only by passing tests, not
// a signature), SR-CMP-002 (a usable role; the reason shown where Issue
// would be), SR-CMP-004 (the admin needs a grant to approve or issue),
// SR-CMP-005 (holder training at Issue); permit_types.toml approvals,
// controls.toml confirm_role.

import type { Article } from "../model";

export const approvingAndIssuing: Article = {
  id: "approving-and-issuing",
  kind: "guide",
  title: "Approving and issuing",
  summary: "Approving or rejecting a request, confirming controls, and issuing so the work may start",
  keywords: ["approve", "approval", "reject", "issue", "activate", "start work", "confirm", "controls", "fire watch", "barrier", "blocked", "waiting on"],
  audience: ["area-authority", "issuer", "fire-watch"],
  body: [
    {
      kind: "p",
      text: "A requested permit goes through three checks before work starts: an area authority approves it, the people named for its controls confirm them, and an issuer issues it. Each step is signed. The Waiting on panel on the permit shows the steps the server allows you right now.",
    },
    {
      kind: "steps",
      items: [
        "Approve: the area authority assesses the area and approves the permit, or rejects it. Permo checks the work against everything else on site first. If the answer is not allowed, the approval is refused and the permit stays requested. If it is allowed with controls, the controls are added to the permit.",
        "Confirm the controls: each control is confirmed by the role the site's rules name for it, for example a fire watch confirms the fire watch. A gas test control is not signed by anyone: only a passing gas test of every room of the work satisfies it.",
        "Issue: the issuer confirms the area, the controls and the people are ready, and issues the permit. It becomes active and the work may start.",
      ],
    },
    {
      kind: "p",
      text: "Once approved, the permit holds its space and time: other work that clashes with it is not allowed there. Permo keeps checking. If something changes and the approved permit is no longer allowed, it is marked blocked and Issue is refused until the cause is cleared.",
    },
    {
      kind: "p",
      text: "Issue is refused until every control is confirmed and still valid, every system the work needs isolated is under a verified isolation the permit has joined, every room has a passing gas test where one is needed, and the holder's training is current where the permit type needs it. Some controls only count for a set time and must be confirmed again after that. When a step is missing for training, the permit says why in place of the button.",
    },
    {
      kind: "who",
      roles: ["area-authority"],
      text: "Approve or reject a requested permit.",
    },
    {
      kind: "who",
      roles: ["issuer"],
      text: "Issue an approved permit. The issuer's own training must be current.",
    },
    {
      kind: "who",
      roles: ["fire-watch"],
      text: "Confirm the fire watch control. The fire watch's own training must be current.",
    },
    {
      kind: "note",
      text: "A site admin can't approve or issue without being granted that role, whatever training the admin has.",
    },
    { kind: "links", articles: ["signing", "running-work", "gas-tests", "isolations"] },
  ],
};
