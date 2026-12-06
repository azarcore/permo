// Restates: competency design §5.2 (records: pass day, last day defaulting
// to the course's validity, never edited; renewals; withdraw), §7 (People
// screen); SR-CMP-003 (withdrawing never needs training), SR-CMP-006
// (signed work stands after a lapse or withdrawal), SR-CMP-007 (only a
// competency assessor or site admin records or withdraws; nobody their own),
// SR-CMP-008 (the admin records training for others without training),
// SR-CMP-010 (roles usable or not, records current / expiring in 30 days /
// expired / withdrawn; certificate and reason texts only to the person,
// assessors and admins); docs/operations.md "Training", "Recording and
// withdrawing", "What a lapse stops" (UTC days); docs/web-ui.md "People".

import type { Article } from "../model";

export const peopleAndTraining: Article = {
  id: "people-and-training",
  kind: "guide",
  title: "People and training records",
  summary: "Who holds which role, recording and withdrawing training, and who sees what",
  keywords: ["people", "training", "course", "record training", "withdraw training", "certificate", "renewal", "assessor", "competency", "expired", "can't be used"],
  audience: ["competency-assessor", "site-admin"],
  screens: ["people"],
  body: [
    {
      kind: "p",
      text: "People shows everyone with a role on this site: their roles and their training, newest first. A role whose course is not current reads \"can't be used\", with the course missing for it. Training reads current until a day, expires in some days (its last 30 days), expired, or withdrawn.",
    },
    {
      kind: "steps",
      items: [
        "Choose Record training.",
        "Pick the person and the course.",
        "Enter the day they passed it. It can't be in the future.",
        "Check the last day it counts. It starts at the most the course allows; an earlier day is fine, a later one is refused.",
        "Enter the certificate reference, then sign.",
      ],
    },
    {
      kind: "p",
      text: "A record is never edited or deleted. A renewal is a new record, and any current record of a course counts. A mistake is withdrawn and recorded again.",
    },
    {
      kind: "p",
      text: "Withdraw training after an incident, a revoked certificate or a mistake: give a reason, then sign. Withdrawn training stops counting at once. Work the person already signed while it was current stays valid. Withdrawing never needs current training.",
    },
    {
      kind: "note",
      text: "Nobody can record or withdraw their own training, a site admin included. Ask another competency assessor or a site admin.",
    },
    {
      kind: "p",
      text: "Everyone with a role can see who holds which role and their training dates. The certificate reference and the reason for a withdrawal are shown only to that person, competency assessors and site admins.",
    },
    {
      kind: "p",
      text: "A record counts through the whole of its last day. Days are counted in UTC, so the change can come a few hours early or late in local time.",
    },
    {
      kind: "who",
      roles: ["competency-assessor", "site-admin"],
      text: "Record and withdraw training for other people.",
    },
    { kind: "links", articles: ["roles-and-training"] },
  ],
};
