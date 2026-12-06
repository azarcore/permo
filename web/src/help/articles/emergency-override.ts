// Restates: platform design §15.9 (only a human with the override-authority
// role; reason, category, re-authentication, a time limit; the verdict stays
// red; conflicting active permits suspended; a dedicated report; ruling S11
// return to the gate, ruling S18 not an approval); SR-OVR-001 (when an
// override is allowed: a red verdict, from requested, approved or suspended
// only, within the window; reason 1-500 characters, a category, 1 to the
// site's maximum minutes), SR-OVR-002 (conflicting active neighbours are
// suspended), SR-OVR-003 (it ends at expiry and the permit goes back to the
// step it came from, never plain active); SR-GAS-006 ("override never
// covers unsafe air", nor a missing gas test), SR-CMP-005 (holder training:
// an override never covers an untrained holder), SR-ISO-001 (never a missing
// isolation), SR-ISO-009 (never live work on a locked-out system),
// SR-CMP-004 (the admin needs a grant of override authority); SR-OVR-001
// (an overridden permit is not suspended by red re-checks before expiry),
// SR-GAS-006/SR-GAS-009 (overridden work is still suspended for unsafe air
// or gas evidence), SR-ISO-002 (and for a lost isolation it joined),
// SR-ISO-009 (and for a lockout of a system it needs live); book.rs
// `is_valid` (Suspend is allowed from ActiveOverridden); permo-server
// `overrides` route (report for site admins and area authorities);
// web/src/copy.ts copy.override, copy.overrides.

import type { Article } from "../model";

export const emergencyOverride: Article = {
  id: "emergency-override",
  kind: "guide",
  title: "Emergency override",
  summary: "When an override is allowed, what it never covers, and the overrides report",
  keywords: ["override", "emergency", "overridden", "overrides report", "category", "duration"],
  audience: ["override-authority", "area-authority", "site-admin"],
  screens: ["overrides"],
  body: [
    {
      kind: "p",
      text: "In an emergency, an override authority can let one permit's work go ahead for a short time while Permo's answer for it is not allowed, for example because of a clash with other work or a closed area. The answer stays not allowed: the permit shows as overridden, by whom and why.",
    },
    {
      kind: "note",
      text: "An override never covers unsafe air, a missing passing gas test, a holder whose training is not current, a system not under a verified isolation, or live work on a locked-out system. Permo refuses those overrides and does not offer them; the permit says why. The cause must be fixed instead.",
    },
    {
      kind: "steps",
      items: [
        "On the permit, choose Emergency override.",
        "Say what the emergency is, without personal data, and pick a category from the site's list.",
        "Set how many minutes it lasts, up to the site's limit.",
        "Sign with your password.",
      ],
    },
    {
      kind: "p",
      text: "A permit can be overridden only while it is requested, approved or suspended, and never past the end of its time. Every other active permit that clashes with it is suspended by the system at once.",
    },
    {
      kind: "p",
      text: "When the time is up, the override ends by itself and the permit goes back to the step it came from, never straight to active. The normal steps must then be finished before work continues. An override of a requested permit is not an approval: an area authority must still approve it.",
    },
    {
      kind: "p",
      text: "While the override runs, a new clash or a closed area does not suspend the overridden work, not even an evacuation closure. Permo still suspends it by itself for the causes an override never covers: unsafe air, a gas test that no longer counts, an isolation it joined reported lost, or a lockout of a system it needs live. Anyone who may suspend the permit can still suspend it at any time, and in an evacuation they should.",
    },
    {
      kind: "p",
      text: "Every override is signed, recorded in the site log, and listed in the Overrides report with who, why, the category, when it was signed and when it expires. The Overview shows the overrides in effect.",
    },
    {
      kind: "who",
      roles: ["override-authority"],
      text: "Override a permit. A site admin needs this role granted too.",
    },
    {
      kind: "who",
      roles: ["site-admin", "area-authority"],
      text: "Read the Overrides report.",
    },
    { kind: "links", articles: ["running-work", "gas-tests", "isolations", "roles-and-training"] },
  ],
};
