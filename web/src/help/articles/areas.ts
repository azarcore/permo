// Restates: platform design §15.1 (an area closure creates `area-closed`, to
// which every work type is sensitive), §15.4 (active work there is suspended
// by the system); SR-CNF-005 (work in a closed area is not allowed with
// reason AreaClosed), SR-PCK-003 (area-closed is always forbidden),
// SR-SRV-001 (closing an area over active work suspends it), SR-PMT-005 (a
// later green re-check does not resume it), SR-CMP-002 (reopening is
// risk-increasing: a usable role), SR-CMP-003 (closing never needs
// training), SR-CMP-004 (the site admin stands in for the area authority
// here only); permo-runtime `may_close_area` / `may_reopen_area`;
// docs/operations.md "Clearing unsafe air" (closing and reopening does not
// touch unsafe air); web/src/copy.ts copy.areas (recorded, not signed).

import type { Article } from "../model";

export const areas: Article = {
  id: "areas",
  kind: "guide",
  title: "Closing and reopening areas",
  summary: "Close an area so no work may go on there, and reopen it when it is safe",
  keywords: ["area", "close area", "closed area", "reopen", "evacuate", "evacuation", "cordon", "keep out"],
  audience: ["area-authority", "site-admin"],
  screens: ["areas"],
  body: [
    {
      kind: "p",
      text: "Closing an area makes every space in it not allowed for any work while it is closed. Work already active there is suspended by the system at once. Closed areas show on the map with a dashed outline.",
    },
    {
      kind: "steps",
      items: [
        "Open Areas and go to Close an area.",
        "Give it a short id for the site log and a label people will see, such as \"Plant room evacuated\".",
        "Pick a space, or enter a box.",
        "Say from when. Leave the end empty to keep it closed until someone reopens it.",
        "Choose Close area.",
      ],
    },
    {
      kind: "p",
      text: "Closing an area is recorded in the site log but not signed. It never needs current training, so it is always there to stop work.",
    },
    {
      kind: "p",
      text: "Reopen makes the spaces available for work again. Reopening needs the area authority role in use, with its training current if the site's rules give it a course. Reopening does not restart suspended work: an issuer resumes each permit, after Permo checks it again. Closing or reopening an area does not change unsafe air: only a passing gas test clears that.",
    },
    {
      kind: "who",
      roles: ["area-authority", "site-admin"],
      text: "Close and reopen areas.",
    },
    { kind: "links", articles: ["running-work", "gas-tests"] },
  ],
};
