// Restates: SR-CMP-002 (a role whose courses are not current can't be used
// for risk-increasing steps; the person keeps the role), SR-CMP-003 (stopping
// work never needs training), SR-CMP-004 (the site admin stands in only for
// gas tester, isolation authority and area authority jobs, with their
// training current), SR-CMP-006 (a lapse does not stop running work; signed
// steps stand), SR-CMP-008 (admin-only actions need no training), SR-CMP-010
// (expiring within 30 days); competency design §5.2, §5.3, §7 (Me shows your
// own training); docs/operations.md "Training" and "What a lapse stops";
// docs/web-ui.md "People" and "Me".

import type { Article } from "../model";

export const rolesAndTraining: Article = {
  id: "roles-and-training",
  kind: "guide",
  title: "Your roles and training",
  summary: "What the Me screen shows, roles you can and can't use, and what expiring training means",
  keywords: ["me", "my roles", "role", "account", "expiring", "expires", "renew", "renewal", "can't be used", "usable", "site admin"],
  audience: "everyone",
  screens: ["me"],
  body: [
    {
      kind: "p",
      text: "Me shows who is signed in, the site, your roles here and your training. On a phone, Me is in the bar along the bottom.",
    },
    {
      kind: "p",
      text: "A role is the job you do on this site, such as issuer or gas tester. A site admin gives you a role. Some roles also need a course, and a competency assessor or a site admin records it when you pass.",
    },
    {
      kind: "p",
      text: "If a course a role needs is not current (it expired, it was withdrawn, or it was never recorded), you keep the role but you can't use it to start or continue work. The role shows as \"can't be used\" with the missing course. Steps such as issuing, resuming, approving, confirming a control, passing a gas test or locking an isolation are refused until the course is current again, and those buttons are not offered.",
    },
    {
      kind: "note",
      text: "Stopping work never needs current training. With a lapsed course you can still suspend, cancel, reject, complete or close a permit, close an area, take a permit off an isolation, report a lost isolation, report gas, record a failing or incomplete gas test, and withdraw training.",
    },
    {
      kind: "p",
      text: "Training shows \"Expires in n days\" for its last 30 days. Book the renewal before then. Work already running is not stopped when your training lapses, and steps you signed while it was current stay valid. But once that work stops, it can't be resumed until the course is current again.",
    },
    {
      kind: "p",
      text: "A permit holder may need training too. Some permit types, such as hot work or confined space entry, need the holder's course to be current when the permit is requested, issued or resumed, and when a handover is accepted.",
    },
    {
      kind: "p",
      text: "A site admin grants roles and records training for others without needing a course. The admin also stands in for three jobs only: recording gas tests, the isolation authority's steps (define, plan, lock, verify, remove), and closing and reopening areas. For a passing gas test, the isolation authority's steps and reopening an area, the admin needs the same current training as anyone in that role. Closing an area and a failing or incomplete gas test never need training. Every other role, such as issuer, fire watch, override authority or requester, needs a real grant, the admin's included.",
    },
    {
      kind: "who",
      roles: ["competency-assessor", "site-admin"],
      text: "Record your renewed training. Nobody can record their own.",
    },
    { kind: "links", articles: ["people-and-training", "running-work"] },
  ],
};
