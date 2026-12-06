// FAQ: the general stuck moments.
// Restates: help design §7.7.4 (the generic answer, verbatim); platform
// design §7.2/§7.3 (green, conditional, red; fail-closed: unknown or invalid
// input is red), §15.4 (red re-checks suspend active work by the system;
// nothing resumes by itself); SR-ENG-004/005/006 (unknown work type, invalid
// input and a failed check are red), SR-ENG-010 (an ended permit keeps
// blocking until closed), SR-PMT-005 (a green re-check does not resume),
// SR-OVR-001 (overridden work is not suspended by red re-checks), SR-WEB-001
// (grey is not current, never a verdict); SR-PMT-001 (Forbidden names the
// role); SR-CMP-002 (a step missing for training says why where its button
// would be, the caller's own training or the holder's: `blocked`),
// SR-CMP-003 (stopping work never needs training), SR-CMP-005 (holder
// training), SR-CMP-007 (nobody records their own training), SR-PMT-008
// (handover from active or suspended, both parties sign); book.rs
// `is_valid` (cancel from draft or approved; close from awaiting close or
// expired); SR-ISO-005 and SR-GAS-004 (reporting a lost isolation or gas
// needs any role at the site), permo-runtime `NoSiteRole`; packs/
// facility-maintenance/permit_types.toml approvals and controls.toml
// confirm roles (who does what), SR-CMP-004 (the site admin stands in only
// for gas tests, isolation steps and areas), SR-CMP-008 (admin-only
// actions); web/src/copy.ts copy.outcome.errors.NoSiteRole.

import type { Article } from "../../model";
import { ARole, aRole } from "./words";

export const generic: Article = {
  id: "generic",
  kind: "faq",
  title: "Why did Permo refuse this?",
  summary: "What to do when a step is refused for a reason help does not know yet",
  keywords: ["refused", "why", "not allowed", "error"],
  audience: "everyone",
  answers: ["generic"],
  body: [
    {
      kind: "p",
      text: "Permo refused this step. The lines above say why. A site admin can explain the rule that applies.",
    },
    { kind: "links", articles: ["who-can-fix-this"] },
  ],
};

export const whyRed: Article = {
  id: "why-red",
  kind: "faq",
  title: "Why is my permit or this space red?",
  summary: "What green, amber, red and grey mean, and where the reasons come from",
  keywords: ["red", "amber", "green", "grey", "gray", "not allowed", "colour", "color", "verdict", "reason", "why"],
  audience: "everyone",
  body: [
    {
      kind: "p",
      text: "Permo answers every check in one of three ways: allowed (green), allowed with controls (amber), or not allowed (red). Grey is not an answer: it means the live link to the server dropped, so Permo won't show an old answer as current.",
    },
    {
      kind: "p",
      text: "Each answer lists its reasons. Choose Why? beside a reason to see what it means and who can clear it. The usual reasons are other work nearby, a pair of work types the site's rules never allow together or allow only with controls, a closed area, unsafe air, a locked-out system, and a control that is missing or has run out.",
    },
    {
      kind: "p",
      text: "When Permo can't be sure, it answers not allowed rather than guess: for example when the place or time is not valid, the work type is not in the site's rules, or one of its checks could not be completed.",
    },
    {
      kind: "p",
      text: "Active work that turns red is suspended by the system, and it never resumes by itself, even once the cause is gone: an issuer resumes it after Permo checks it again. Work under an emergency override is not suspended by a new clash or a closed area, only by unsafe air, a gas test that no longer counts, a lost isolation or a lockout of a system it needs live.",
    },
    {
      kind: "p",
      text: "A permit that is complete, or whose time ran out, still holds its space and keeps other work red there until an area authority closes it.",
    },
    { kind: "links", articles: ["check-here", "getting-around", "running-work", "who-can-fix-this"] },
  ],
};

export const buttonMissing: Article = {
  id: "button-missing",
  kind: "faq",
  title: "Why is a button missing?",
  summary: "Steps are offered only when you may take them now: training, roles and the permit's state",
  keywords: ["button", "missing", "can't find", "where is", "not offered", "greyed out", "blocked", "refused", "issue", "resume", "accept handover"],
  audience: "everyone",
  answers: ["blocked-step"],
  body: [
    {
      kind: "p",
      text: "Permo offers only the steps the server allows you right now. A step is missing for one of three reasons.",
    },
    {
      kind: "p",
      text: "Training. You hold the role, but a course it needs is not current, or the permit holder's course is not. For Issue, Resume and Accept handover, the permit shows a line saying which course is missing and whose. For other steps, such as Approve, Hand over or confirming a control, the button is simply not offered; your own training is on the Me screen. You keep the role, but you can't use it to start or continue work until the course is current again.",
    },
    {
      kind: "p",
      text: (ctx) =>
        `Role. You don't hold a role the step needs, so it is not shown at all. ${ARole(ctx, "site-admin")} gives roles.`,
    },
    {
      kind: "p",
      text: "State. The step isn't possible in the permit's current state: for example Cancel once work has started, or Close before the work is complete.",
    },
    {
      kind: "p",
      text: (ctx) =>
        `Training is fixed by recording the renewed course. ${ARole(ctx, "competency-assessor")} or ${aRole(ctx, "site-admin")} records it, never the person themselves. If it is the holder's training, an active or suspended permit can be handed over to someone whose training is current, who must accept it.`,
    },
    {
      kind: "note",
      text: "Stopping work never needs current training. Suspend, Cancel, Reject, Complete work and Close are still offered where you hold the role for them and the permit's state allows them.",
    },
    {
      kind: "who",
      roles: ["competency-assessor", "site-admin"],
      text: "Record renewed training for someone else.",
    },
    { kind: "links", articles: ["training-expired-what-can-i-do", "running-work", "roles-and-training"] },
  ],
};

export const whoCanFixThis: Article = {
  id: "who-can-fix-this",
  kind: "faq",
  title: "Who can fix this?",
  summary: "Which role does what, so you know who to ask",
  keywords: ["who", "who can", "ask", "role", "roles", "contact", "fix", "help", "responsible"],
  audience: "everyone",
  body: [
    {
      kind: "p",
      text: "The site's rules say which role takes each step, and a refusal names the role it needs. On most sites the jobs are shared out like this.",
    },
    {
      kind: "who",
      roles: ["requester"],
      text: "Request a permit, hand it over or accept a handover, complete the work, and cancel a draft or approved permit.",
    },
    {
      kind: "who",
      roles: ["area-authority"],
      text: "Approve or reject a requested permit, suspend work, close a permit once the work is complete or its time ran out, cancel a draft or approved permit, confirm a barrier, close and reopen areas, and take a permit off an isolation.",
    },
    {
      kind: "who",
      roles: ["issuer"],
      text: "Issue an approved permit so work may start, suspend work, and resume suspended work.",
    },
    { kind: "who", roles: ["fire-watch"], text: "Confirm the fire watch control." },
    {
      kind: "who",
      roles: ["gas-tester"],
      text: "Record gas tests. A passing test clears unsafe air and lets work that needs a gas test go ahead.",
    },
    {
      kind: "who",
      roles: ["isolation-authority"],
      text: "Define systems, and plan, lock, verify and remove isolations.",
    },
    {
      kind: "who",
      roles: ["competency-assessor"],
      text: "Record and withdraw other people's training.",
    },
    {
      kind: "who",
      roles: ["override-authority"],
      text: "Sign an emergency override, within the site's limits.",
    },
    {
      kind: "who",
      roles: ["site-admin"],
      text: "Give and remove roles, record and withdraw other people's training, and change the site's rules. A site admin stands in only for recording gas tests, the isolation authority's steps (define, plan, lock, verify, remove), and closing and reopening areas.",
    },
    {
      kind: "p",
      text: "Anyone with a role at the site can report gas or a lost isolation, with or without current training.",
    },
    { kind: "links", articles: ["roles-and-training", "no-role-at-this-site"] },
  ],
};

export const noRoleAtThisSite: Article = {
  id: "no-role-at-this-site",
  kind: "faq",
  title: "I have no role at this site",
  summary: "How to get a role, and what to do about danger before you have one",
  keywords: ["no role", "no roles", "new", "access", "join", "permission", "not a member", "can't do anything"],
  audience: "everyone",
  answers: ["NoSiteRole"],
  body: [
    {
      kind: "p",
      text: "A role is the job you do on this site, such as requester or gas tester. Without a role at this site, Permo refuses its steps, even reporting gas or a lost isolation, which need some role here.",
    },
    {
      kind: "steps",
      items: [
        (ctx) => `Ask ${aRole(ctx, "site-admin")} to give you the role for your job.`,
        (ctx) =>
          `If the role needs a course, show your certificate to ${aRole(ctx, "competency-assessor")} or ${aRole(ctx, "site-admin")}, who records it.`,
      ],
    },
    {
      kind: "note",
      text: "Until then, if you notice gas or an isolation that can't be relied on, keep people away and tell the person in charge of the area, or anyone with a role here, at once.",
    },
    { kind: "who", roles: ["site-admin"], text: "Give roles." },
    { kind: "links", articles: ["roles-and-training", "who-can-fix-this"] },
  ],
};
