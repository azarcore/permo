// FAQ: emergency override refusals.
// Restates: SR-OVR-001 (override authority only; a red verdict only; from
// requested, approved or suspended, never after the window ended; reason
// 1-500 characters not blank, a category from the list, 1 to the site's
// maximum minutes; an expiry at or before the window start is refused;
// anything else InvalidOverride), book.rs `override_permit` /
// `override_admissible` (the order of the checks; "the active packs define
// no override rules"), SR-GAS-006 (refused GasEvidenceMissing without a
// covering pass; refused AtmosphereUnsafe in unsafe air), SR-ISO-001
// (refused without a verified, joined isolation), SR-ISO-002 (and while
// joined to a lost one), SR-ISO-009 (refused SystemLockedOut for live work
// on a locked-out system; not offered), SR-ISO-003 (held from the first
// locked point, through verified and while lost), SR-ISO-004 (remove only
// once no permit is joined), SR-CMP-005 (an untrained holder; not offered;
// the permit view says why: `override_blocked`), SR-GAS-001 (work outside
// the mapped rooms never covered), SR-GAS-003 (only a complete pass clears),
// SR-GAS-013 (floor markings); permo-server views.rs `override_blocked`;
// web/src/copy.ts copy.outcome.errors / hints for InvalidOverride,
// GasEvidenceMissing, AtmosphereUnsafe, SystemLockedOut,
// copy.permits.overrideBlocked.

import type { Article } from "../../model";
import { ARole, aRole, role } from "./words";

export const invalidOverride: Article = {
  id: "invalid-override",
  kind: "faq",
  title: "Why is this override outside the site's rules?",
  summary: "An override needs the right state, a reason, a category and a duration within the limit",
  keywords: ["override", "invalid override", "reason", "category", "duration", "minutes", "limit"],
  audience: ["override-authority"],
  answers: ["InvalidOverride"],
  body: [
    {
      kind: "p",
      text: "This override is outside the site's override rules, so it was refused and nothing changed. An override must meet every one of these:",
    },
    {
      kind: "p",
      text: "The permit is requested, approved or suspended, and its time has not ended. The reason is 1 to 500 characters and not blank. The category is one from the site's list. The duration is from 1 minute up to the site's limit, and the override must end after the permit's start time.",
    },
    {
      kind: "p",
      text: "An override is only for work Permo answers not allowed. If the answer is allowed, take the normal steps instead. And the site's rules must define overrides at all.",
    },
    { kind: "who", roles: ["override-authority"], text: "Sign an emergency override." },
    { kind: "links", articles: ["emergency-override"] },
  ],
};

export const overrideBlocked: Article = {
  id: "override-blocked",
  kind: "faq",
  title: "Why is the emergency override refused on this permit?",
  summary: "The override would be refused for a cause it never covers, so it is not offered",
  keywords: ["override refused", "override not offered", "override blocked", "emergency override"],
  audience: ["override-authority"],
  answers: ["override-blocked"],
  body: [
    {
      kind: "p",
      text: (ctx) =>
        `You hold the ${role(ctx, "override-authority")} role, but Permo would refuse an override of this permit, so it is not offered. The line says why: the holder's training is not current, a system is not under a verified isolation, no passing gas test covers a room, the air is unsafe, or a system the work needs live is locked out.`,
    },
    {
      kind: "p",
      text: "An override never covers any of these. The cause must be fixed instead: the holder's training recorded by a competency assessor or a site admin, a verified isolation joined, a passing gas test of each room, or the isolation removed once the plant can go back into service.",
    },
    { kind: "links", articles: ["emergency-override", "isolations", "gas-tests", "holder-training-not-current"] },
  ],
};

export const gasEvidenceMissing: Article = {
  id: "gas-evidence-missing",
  kind: "faq",
  title: "Why is this refused when a room has no passing gas test?",
  summary: "An override never covers a missing gas test",
  keywords: ["gas test", "no passing gas test", "override", "gas evidence", "not covered"],
  audience: ["override-authority", "gas-tester"],
  answers: ["GasEvidenceMissing"],
  body: [
    {
      kind: "p",
      text: "The work needs a passing gas test of every room it covers, and at least one room has none that still counts. The lines above name the rooms. An emergency override never covers a missing gas test, so the override was refused and nothing changed.",
    },
    {
      kind: "steps",
      items: [
        (ctx) => `${ARole(ctx, "gas-tester")} records a complete passing test of each room named.`,
        "Then take the step again.",
      ],
    },
    {
      kind: "p",
      text: "Work drawn partly outside the mapped rooms can never be covered by a gas test, and a floor's test never counts for a permit.",
    },
    { kind: "who", roles: ["gas-tester", "site-admin"], text: "Record gas tests." },
    { kind: "links", articles: ["gas-tests", "emergency-override"] },
  ],
};

export const atmosphereUnsafeRefusal: Article = {
  id: "atmosphere-unsafe-refused",
  kind: "faq",
  title: "Why is this refused because the air is unsafe?",
  summary: "Unsafe air in or near the work; only a passing gas test clears it",
  keywords: ["unsafe air", "air", "gas", "atmosphere", "refused", "override"],
  audience: "everyone",
  answers: ["AtmosphereUnsafe"],
  body: [
    {
      kind: "p",
      text: "A failed gas test or a report of gas made the air unsafe in or near the work. Work sensitive to that gas is not allowed there while it is unsafe, and an emergency override never covers unsafe air, so the step was refused and nothing changed.",
    },
    {
      kind: "steps",
      items: [
        "Keep people out. Make the room safe: stop the source and ventilate.",
        (ctx) =>
          `${ARole(ctx, "gas-tester")} records a complete passing test of the room. It clears the room at once. If a whole floor is marked unsafe, the floor itself must also be tested clear.`,
        "Then take the step again.",
      ],
    },
    {
      kind: "note",
      text: "Unsafe air never clears with time, and closing or reopening an area does not change it.",
    },
    { kind: "who", roles: ["gas-tester", "site-admin"], text: "Record a passing gas test." },
    { kind: "links", articles: ["gas-tests", "unsafe-floor"] },
  ],
};

export const systemLockedOutRefusal: Article = {
  id: "system-locked-out-refused",
  kind: "faq",
  title: "Why is this refused because a system is locked out?",
  summary: "The work needs a system live that an isolation holds locked out",
  keywords: ["locked out", "lockout", "live", "system", "isolation", "override"],
  audience: "everyone",
  answers: ["SystemLockedOut"],
  body: [
    {
      kind: "p",
      text: "This work needs a system kept live, and an isolation holds that system locked out. Live work on a locked-out system is never allowed, and an emergency override never covers it, so the step was refused and nothing changed.",
    },
    {
      kind: "p",
      text: "A system is locked out from the first locked point of an isolation until the isolation is removed, including while the isolation is reported lost.",
    },
    {
      kind: "steps",
      items: [
        "If the work can be done with the system dead, plan it that way in a new permit.",
        (ctx) =>
          `Otherwise the isolation must be removed first: every permit leaves it, then ${aRole(ctx, "isolation-authority")} removes it once the plant can safely go back into service.`,
      ],
    },
    { kind: "who", roles: ["isolation-authority", "site-admin"], text: "Remove an isolation." },
    { kind: "links", articles: ["isolations"] },
  ],
};
