// FAQ: one answer per reason family of a verdict (help design §7.7.2).
// Restates: platform design §7.2 (fail-closed: invalid input, unknown ids
// and failed checks are red), §7.3 (green, conditional, red), §15.1 (area
// closures; hazards and reach), §15.2 (conditional verdicts add controls,
// confirmed before issue), §15.3 (reach, the floor below), §15.4 (red
// re-checks suspend active work by the system; nothing resumes by itself);
// SR-ENG-004 (unknown work type red), SR-ENG-005 (invalid input red),
// SR-ENG-006/007 (a constraint error or panic is red, ConstraintFailure),
// SR-ENG-010 (an ended permit keeps blocking until closed), SR-CNF-001..004
// (hazard conflicts and the matrix; sparks and gas reach the floor below),
// SR-CNF-005 (area closure red, AreaClosed), SR-CNF-006 (unknown work types
// and hazards never fall through), SR-PCK-003 (area-closed always
// forbidden), SR-PMT-004 (controls confirmed by the pack's role before
// issue), SR-PMT-005 (a green re-check does not resume), SR-PMT-006 (a
// completed permit keeps blocking until closed), SR-GAS-001 (the gas test
// control holds only while a pass covers every room), SR-GAS-002 (unsafe
// air reds sensitive work within reach and suspends it), SR-GAS-003 (only a
// complete pass clears; nothing clears with time), SR-GAS-006 (an override
// never covers unsafe air), SR-GAS-009 (a pass running out), SR-GAS-013
// (floor markings), SR-ISO-003 (live work red while any isolation holds the
// system, from the first locked point, through verified and while lost),
// SR-ISO-004 (remove once no permit is joined), SR-ISO-009 (an override
// never covers live work on a locked-out system), SR-CMP-002/004 (reopening
// needs a usable role; the admin stands in for the area authority there);
// controls.toml (confirm roles; `valid_for_minutes`); web/src/copy.ts
// copy.reasons (the line texts these answers explain).

import type { Article } from "../../model";
import { ARole, aRole, role } from "./words";

export const reasonHazard: Article = {
  id: "reason-hazard",
  kind: "faq",
  title: "Why does other work nearby make this red or amber?",
  summary: "A hazard from other work reaches this place, and this work is sensitive to it",
  keywords: ["hazard", "hazards", "other work", "under way", "nearby", "clash", "conflict", "sparks", "flammable"],
  audience: "everyone",
  answers: ["hazard"],
  body: [
    {
      kind: "p",
      text: "Work already approved or under way nearby creates a hazard, such as sparks or flammable gas, that reaches this place, and this work is sensitive to it. Each hazard reaches as far as the site's rules set, and some reach the floor below. The line names the other permit and its hazards.",
    },
    {
      kind: "p",
      text: "Depending on the site's rules, the answer is not allowed, or allowed only with controls such as a fire watch.",
    },
    {
      kind: "p",
      text: (ctx) =>
        `Plan the work for a time or place clear of the other work, or wait until that permit ends. A permit that is complete or whose time ran out still blocks until ${aRole(ctx, "area-authority")} closes it. The ${role(ctx, "area-authority")} who approves work here can help plan around it.`,
    },
    { kind: "links", articles: ["why-red", "requesting-a-permit"] },
  ],
};

export const reasonMatrixForbidden: Article = {
  id: "reason-matrix-forbidden",
  kind: "faq",
  title: "Why is this work never allowed near the other work?",
  summary: "The site's rules never allow these two kinds of work near each other",
  keywords: ["never allowed", "forbidden", "matrix", "work types", "near", "together"],
  audience: "everyone",
  answers: ["matrix-forbidden"],
  body: [
    {
      kind: "p",
      text: "The site's rules never allow these two kinds of work near each other, for example hot work near gas line work. No control makes it allowed.",
    },
    {
      kind: "p",
      text: (ctx) =>
        `It stays not allowed while the other permit holds the space: until it is closed or cancelled. Plan the work for another time or place, and talk to ${aRole(ctx, "area-authority")} about the order of the work.`,
    },
    { kind: "links", articles: ["why-red", "requesting-a-permit"] },
  ],
};

export const reasonMatrixConditional: Article = {
  id: "reason-matrix-conditional",
  kind: "faq",
  title: "Why does this work need controls near the other work?",
  summary: "Allowed with controls: amber",
  keywords: ["amber", "needs controls", "conditional", "allowed with controls", "matrix", "fire watch"],
  audience: "everyone",
  answers: ["matrix-conditional"],
  body: [
    {
      kind: "p",
      text: "The site's rules allow these two kinds of work near each other only with controls, such as a fire watch. The answer is amber: allowed with controls.",
    },
    {
      kind: "p",
      text: "When the permit is approved, the controls it needs are added to it. Each must be confirmed by the role the site's rules name for it before the work can be issued.",
    },
    { kind: "links", articles: ["approving-and-issuing", "why-red"] },
  ],
};

export const reasonAreaClosed: Article = {
  id: "reason-area-closed",
  kind: "faq",
  title: "Why is this area closed?",
  summary: "No work is allowed in a closed area until it is reopened",
  keywords: ["closed", "area closed", "closed area", "evacuation", "reopen", "cordon"],
  audience: "everyone",
  answers: ["area-closed"],
  body: [
    {
      kind: "p",
      text: "Someone closed this area, for example for an evacuation. No work is allowed in it while it is closed, and active work there was suspended by the system, unless it runs under an emergency override. The line gives the area's label.",
    },
    {
      kind: "p",
      text: (ctx) =>
        `${ARole(ctx, "area-authority")} or ${aRole(ctx, "site-admin")} reopens it once it is safe, with current training where the site's rules give the role a course. Reopening does not restart suspended work: ${aRole(ctx, "issuer")} resumes each permit after Permo checks it again.`,
    },
    { kind: "who", roles: ["area-authority", "site-admin"], text: "Reopen an area." },
    { kind: "links", articles: ["areas", "running-work"] },
  ],
};

export const reasonConstraintFailure: Article = {
  id: "reason-constraint-failure",
  kind: "faq",
  title: "Why does it say a site rule is not met?",
  summary: "One of Permo's checks could not give an answer, so Permo answers not allowed",
  keywords: ["site rule", "rule not met", "constraint", "check failed", "couldn't check"],
  audience: "everyone",
  answers: ["constraint-failure"],
  body: [
    {
      kind: "p",
      text: "One of Permo's checks, named in the line, could not give an answer for this work. Permo never guesses, so it answers not allowed, even when every other check is fine.",
    },
    {
      kind: "p",
      text: (ctx) =>
        `This is not something you can fix on site. Tell ${aRole(ctx, "site-admin")}, with the rule named in the line.`,
    },
    { kind: "links", articles: ["why-red", "who-can-fix-this"] },
  ],
};

export const reasonControlMissing: Article = {
  id: "reason-control-missing",
  kind: "faq",
  title: "Why does it say a control needs confirming?",
  summary: "The work needs a control that is not confirmed yet",
  keywords: ["control", "needs confirmed", "confirm", "missing control", "fire watch", "barrier"],
  audience: "everyone",
  answers: ["control-missing"],
  body: [
    {
      kind: "p",
      text: "This work needs a control, such as a fire watch or a barrier, that is not confirmed yet. Until it is, the work can't be issued or resumed.",
    },
    {
      kind: "p",
      text: (ctx) =>
        `The role the site's rules name for the control confirms it: for example ${aRole(ctx, "fire-watch")} confirms the fire watch. A gas test control is confirmed only by a passing gas test of every room of the work.`,
    },
    { kind: "links", articles: ["approving-and-issuing", "gas-tests"] },
  ],
};

export const reasonControlExpired: Article = {
  id: "reason-control-expired",
  kind: "faq",
  title: "Why does it say a control has expired?",
  summary: "A control counts only for a set time and must be confirmed again",
  keywords: ["control expired", "expired", "confirm again", "fire watch", "gas test", "valid for"],
  audience: "everyone",
  answers: ["control-expired"],
  body: [
    {
      kind: "p",
      text: "This control was confirmed, but it counts only for a set time and that time has run out. Until it is confirmed again, the work can't be issued or resumed.",
    },
    {
      kind: "p",
      text: (ctx) =>
        `The role the site's rules name for the control confirms it again. For a gas test control, ${aRole(ctx, "gas-tester")} records a new passing test of each room; plan retests before a pass runs out.`,
    },
    { kind: "links", articles: ["approving-and-issuing", "gas-tests"] },
  ],
};

export const reasonSystemLockedOut: Article = {
  id: "reason-system-locked-out",
  kind: "faq",
  title: "Why is this red because a system is locked out?",
  summary: "The work needs a system live that an isolation holds locked out",
  keywords: ["locked out", "lockout", "system", "live", "isolation", "isolated"],
  audience: "everyone",
  answers: ["system-locked-out"],
  body: [
    {
      kind: "p",
      text: "This work needs a system kept live, and an isolation holds that system locked out. The line names the system and the isolation. Live work on a locked-out system is never allowed, and an emergency override never covers it.",
    },
    {
      kind: "p",
      text: "The system is locked out from the first locked point until the isolation is removed, including while it is reported lost.",
    },
    {
      kind: "p",
      text: (ctx) =>
        `If the work can be done with the system dead, plan it that way. Otherwise every permit leaves the isolation, then ${aRole(ctx, "isolation-authority")} removes it once the plant can safely go back into service.`,
    },
    { kind: "who", roles: ["isolation-authority", "site-admin"], text: "Remove an isolation." },
    { kind: "links", articles: ["isolations"] },
  ],
};

export const reasonAtmosphereUnsafe: Article = {
  id: "reason-atmosphere-unsafe",
  kind: "faq",
  title: "Why is this red because of unsafe air?",
  summary: "A failed gas test or a report of gas made the air unsafe within reach",
  keywords: ["unsafe air", "air", "gas", "atmosphere", "gas report", "failed test", "toxic", "flammable"],
  audience: "everyone",
  answers: ["atmosphere-unsafe"],
  body: [
    {
      kind: "p",
      text: "A failed gas test or a report of gas made a room's air unsafe, and its hazard reaches this place. The line names the room and the test or report. Work sensitive to that gas is not allowed within reach, and active work sensitive to it is suspended by the system. Work not sensitive to it can still be allowed.",
    },
    {
      kind: "steps",
      items: [
        "Keep people out. Make the room safe: stop the source and ventilate.",
        (ctx) => `${ARole(ctx, "gas-tester")} records a complete passing test of that room. It clears every hazard in the room at once.`,
        (ctx) => `Suspended work stays suspended until ${aRole(ctx, "issuer")} resumes it.`,
      ],
    },
    {
      kind: "note",
      text: "Unsafe air never clears with time, and an emergency override never covers it. If a whole floor is marked unsafe, the floor itself must be tested clear too.",
    },
    { kind: "who", roles: ["gas-tester", "site-admin"], text: "Record a passing gas test." },
    { kind: "links", articles: ["gas-tests", "unsafe-floor", "check-here"] },
  ],
};

export const reasonInvalidInput: Article = {
  id: "reason-invalid-input",
  kind: "faq",
  title: "Why couldn't Permo check this place or time?",
  summary: "The place or time given is not valid, so Permo answers not allowed",
  keywords: ["couldn't check", "invalid", "place", "box", "time", "input"],
  audience: "everyone",
  answers: ["invalid-input"],
  body: [
    {
      kind: "p",
      text: "The place or time given is not valid, for example a box whose corners are the wrong way round, or a time Permo can't record. Permo can't check it, so it answers not allowed rather than guess.",
    },
    {
      kind: "p",
      text: "Enter the place and the time again, or pick a space from the list.",
    },
    { kind: "links", articles: ["why-red", "requesting-a-permit"] },
  ],
};

export const reasonUnknownWorkType: Article = {
  id: "reason-unknown-work-type",
  kind: "faq",
  title: "Why couldn't Permo check this work type?",
  summary: "The site's rules don't define this work type",
  keywords: ["work type", "unknown work type", "couldn't check", "rules"],
  audience: "everyone",
  answers: ["unknown-work-type"],
  body: [
    {
      kind: "p",
      text: "The site's rules don't define this work type, so Permo can't check it and answers not allowed. It can happen when the site's rules change.",
    },
    {
      kind: "p",
      text: (ctx) =>
        `Pick a work type from the list. If the work you need is not there, ask ${aRole(ctx, "site-admin")}, who looks after the site's rules.`,
    },
    { kind: "links", articles: ["why-red"] },
  ],
};

export const reasonUnknownHazard: Article = {
  id: "reason-unknown-hazard",
  kind: "faq",
  title: "Why does Permo not know a hazard here?",
  summary: "The site's rules don't define a hazard this check needs",
  keywords: ["hazard", "unknown hazard", "couldn't check", "rules"],
  audience: "everyone",
  answers: ["unknown-hazard"],
  body: [
    {
      kind: "p",
      text: "A hazard this check needs is not defined in the site's rules, so Permo can't work out what it reaches and answers not allowed.",
    },
    {
      kind: "p",
      text: (ctx) => `This is not something you can fix on site. Tell ${aRole(ctx, "site-admin")}: the site's rules need it.`,
    },
    { kind: "links", articles: ["why-red", "who-can-fix-this"] },
  ],
};

export const reasonNoLevelData: Article = {
  id: "reason-no-level-data",
  kind: "faq",
  title: "Why does Permo have no floor information here?",
  summary: "Permo can't tell which floor this is on, so it answers not allowed",
  keywords: ["floor", "level", "no level data", "couldn't check", "site model"],
  audience: "everyone",
  answers: ["no-level-data"],
  body: [
    {
      kind: "p",
      text: "The site model has no floor information for this place, so Permo can't work out what reaches it from other floors. It answers not allowed rather than guess.",
    },
    {
      kind: "p",
      text: (ctx) =>
        `Check that the place is inside a space of the site, or pick a space from the list. If it is, tell ${aRole(ctx, "site-admin")}.`,
    },
    { kind: "links", articles: ["why-red"] },
  ],
};
