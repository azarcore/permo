// FAQ: training refusals.
// Restates: SR-CMP-002 (a risk-increasing step in a role whose courses are
// not current is refused with TrainingNotCurrent naming role and courses;
// the person keeps the role; the list of risk-increasing steps), SR-CMP-003
// (the risk-reducing steps that never need training, exactly: suspend,
// cancel, reject, complete, close, close an area, leave an isolation, report
// a lost isolation, report gas, record a failing or incomplete gas test,
// withdraw training), SR-CMP-004 (the admin needs the same current
// training where it stands in), SR-CMP-005 (holder training at Request,
// Issue, AcceptHandover on the new holder, and the override; an override
// never covers an untrained holder), SR-CMP-006 (a lapse does not stop
// running work; Resume refused; signed steps stand), SR-CMP-007 (only a
// competency assessor or site admin records or withdraws; never their own:
// SelfRecording), SR-PMT-008 (handover from active or suspended, the new
// holder accepts); book.rs `is_valid` (cancel from draft or approved,
// reject from requested; handover from active or suspended); competency
// design §5.2 (records never edited; renewal is a new record; dates),
// §5.3; web/src/copy.ts copy.outcome.errors / hints for TrainingNotCurrent,
// HolderTrainingNotCurrent, SelfRecording, BadTrainingDates,
// AlreadyWithdrawn.

import type { Article } from "../../model";
import { ARole, aRole, role } from "./words";

export const trainingNotCurrent: Article = {
  id: "training-not-current",
  kind: "faq",
  title: "Why am I refused because my training is not current?",
  summary: "You hold the role, but a course it needs expired, was withdrawn or was never recorded",
  keywords: ["training", "course", "expired", "lapsed", "not current", "withdrawn", "certificate", "renew", "renewal", "competency"],
  audience: "everyone",
  answers: ["TrainingNotCurrent"],
  body: [
    {
      kind: "p",
      text: "You hold the role this step needs, but a course the role needs is not current: it expired, it was withdrawn, or it was never recorded. The lines above name the course and the role. You keep the role, but you can't use it to start or continue work until the course is current again.",
    },
    {
      kind: "steps",
      items: [
        "Renew the course if it has run out.",
        (ctx) =>
          `${ARole(ctx, "competency-assessor")} or ${aRole(ctx, "site-admin")} records your current training. Nobody can record their own.`,
        "Then take the step again.",
      ],
    },
    {
      kind: "p",
      text: "Giving you the role again does not help: the course itself must be current. A site admin standing in for a role needs the same current training. Another person who holds the role with current training may take the step, signing as themselves; never sign under someone else's name.",
    },
    {
      kind: "note",
      text: "Stopping work never needs current training. Where you hold the role for it, you can still suspend work. With any role at the site you can report gas or a lost isolation, and the other steps that make the site safer need no training.",
    },
    {
      kind: "who",
      roles: ["competency-assessor", "site-admin"],
      text: "Record someone else's renewed training.",
    },
    { kind: "links", articles: ["training-expired-what-can-i-do", "roles-and-training", "people-and-training"] },
  ],
};

export const holderTrainingNotCurrent: Article = {
  id: "holder-training-not-current",
  kind: "faq",
  title: "Why am I refused because the holder's training is not current?",
  summary: "This permit type needs its holder to have a current course",
  keywords: ["holder", "holder training", "training", "course", "expired", "not current", "hand over", "handover"],
  audience: "everyone",
  answers: ["HolderTrainingNotCurrent"],
  body: [
    {
      kind: "p",
      text: "Some permit types need the permit holder, the person in charge of the work, to have a current course. The holder's course named above is not current, so the step is refused. It is checked when the permit is requested, issued or resumed, when an emergency override is signed, and when a handover is accepted, then on the person taking the permit over.",
    },
    {
      kind: "p",
      text: "If the holder's training lapses while the work runs, the work is not stopped. But once it is suspended it can't be resumed until the course is current again.",
    },
    {
      kind: "steps",
      items: [
        (ctx) =>
          `${ARole(ctx, "competency-assessor")} or ${aRole(ctx, "site-admin")} records the holder's current training. The holder can't record their own.`,
        "Or give the work to someone whose training is current. While the permit is active or suspended, the holder hands it over and the new holder accepts.",
        (ctx) =>
          `A draft, requested or approved permit can't change holder. Create a new permit naming a holder whose training is current, then cancel this one if it is a draft or approved, or ask ${aRole(ctx, "area-authority")} to reject it if it is requested.`,
      ],
    },
    {
      kind: "note",
      text: "An emergency override never covers a holder whose training is not current.",
    },
    {
      kind: "who",
      roles: ["competency-assessor", "site-admin"],
      text: "Record the holder's renewed training.",
    },
    { kind: "links", articles: ["running-work", "roles-and-training", "requesting-a-permit"] },
  ],
};

export const trainingExpiredWhatCanIDo: Article = {
  id: "training-expired-what-can-i-do",
  kind: "faq",
  title: "My training expired. What can I still do?",
  summary: "Stopping work never needs current training; starting or continuing it does",
  keywords: ["training expired", "expired", "lapsed", "out of date", "what can i do", "still", "stop work", "suspend", "renew"],
  audience: "everyone",
  body: [
    {
      kind: "p",
      text: "You keep your roles. A role whose course is not current can't be used to start or continue work, but stopping work never needs current training.",
    },
    {
      kind: "p",
      text: "Where you hold the role for the step, you can still suspend a permit, cancel a draft or approved permit, reject a requested permit, complete work, close a permit, close an area, leave an isolation (take a permit off it), and withdraw someone else's training. With any role at the site you can report a lost isolation or report gas. A gas tester can still record a failing or incomplete gas test.",
    },
    {
      kind: "p",
      text: "Until the course is current again, the role can't be used to request, approve, issue or resume a permit, hand one over or accept it, confirm a control, sign an emergency override, record a passing gas test, take the isolation steps that start or keep a lockout, or reopen an area. Those buttons are not offered; for Issue, Resume and Accept handover the permit shows a line saying why.",
    },
    {
      kind: "p",
      text: "Work already running is not stopped when your training lapses, and steps you signed while it was current stay valid.",
    },
    {
      kind: "steps",
      items: [
        "Renew the course.",
        (ctx) =>
          `${ARole(ctx, "competency-assessor")} or ${aRole(ctx, "site-admin")} records it. Nobody can record their own.`,
      ],
    },
    {
      kind: "who",
      roles: ["competency-assessor", "site-admin"],
      text: "Record someone else's renewed training.",
    },
    { kind: "links", articles: ["roles-and-training", "people-and-training", "running-work"] },
  ],
};

export const selfRecording: Article = {
  id: "self-recording",
  kind: "faq",
  title: "Why can't I record my own training?",
  summary: "Nobody records or withdraws their own training, a site admin included",
  keywords: ["own training", "myself", "self", "record training", "withdraw training", "assessor"],
  audience: ["competency-assessor", "site-admin"],
  answers: ["SelfRecording"],
  body: [
    {
      kind: "p",
      text: "Nobody can record or withdraw their own training, a site admin included. Someone else must check the certificate, so every record has a second person behind it.",
    },
    {
      kind: "steps",
      items: [
        (ctx) =>
          `Ask another ${role(ctx, "competency-assessor")} or ${aRole(ctx, "site-admin")} to record or withdraw it.`,
      ],
    },
    {
      kind: "who",
      roles: ["competency-assessor", "site-admin"],
      text: "Record and withdraw other people's training.",
    },
    { kind: "links", articles: ["people-and-training"] },
  ],
};

export const trainingRecordRefused: Article = {
  id: "training-record-refused",
  kind: "faq",
  title: "Why was this training record refused?",
  summary: "Dates that are not valid, or training already withdrawn",
  keywords: ["training dates", "pass day", "expiry", "future", "already withdrawn", "record training", "withdraw training"],
  audience: ["competency-assessor", "site-admin"],
  answers: ["BadTrainingDates", "AlreadyWithdrawn"],
  body: [
    {
      kind: "p",
      text: "The training dates are not valid: the day it was passed can't be in the future, and the last day it counts must come after it and not later than the course allows. The form starts the last day at the most the course allows; pick that day or an earlier one.",
    },
    {
      kind: "p",
      text: "This training was already withdrawn, by you or someone else. Nothing more is needed. A record is never edited: to correct a mistake, record the training again.",
    },
    { kind: "links", articles: ["people-and-training"] },
  ],
};
