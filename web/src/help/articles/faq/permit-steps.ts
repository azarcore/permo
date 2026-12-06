// FAQ: permit step refusals.
// Restates: SR-PMT-001 (Forbidden names the needed role), SR-PMT-008
// (handover: only the offered person accepts, only the holder offers or
// withdraws; one offer at a time, not to oneself; accept or withdraw with
// no offer is InvalidTransition), SR-CMP-004 (the site admin stands in only
// for gas tests, isolation steps and areas; every other step needs a
// grant), SR-ISO-004 / isolations design §5.2 (taking another's permit off
// an isolation is the area authority's); book.rs `is_valid` and
// `admissible` (which step from which state; an ended window refuses Issue
// and Resume; cancel from draft or approved, reject from requested, close
// from awaiting close or expired; resume of a permit overridden from
// requested needs approval first, ruling S18 / SR-OVR-001); SR-ENG-010 (an
// expired permit keeps blocking until closed), SR-ISO-004 (and keeps its
// isolations); SR-PMT-002/003 (a refused approval leaves the permit
// requested; Blocked), platform design §7.4 (approved permits marked
// blocked; Issue refused), §15.2; SR-PMT-004 (Issue needs every control
// confirmed, by the pack's confirming role; ControlsNotConfirmed), controls
// valid for a set time (controls.toml `valid_for_minutes`), SR-GAS-001 (the
// gas test control holds only while a pass covers every room; never by
// signature: EvidenceLinked; work outside the rooms never covered),
// SR-GAS-013 (a floor pass never counts for a permit); web/src/copy.ts
// copy.outcome.errors Forbidden, InvalidTransition, Blocked,
// ControlsNotConfirmed, EvidenceLinked.

import type { Article } from "../../model";
import { ARole, aRole, role } from "./words";

export const forbidden: Article = {
  id: "forbidden",
  kind: "faq",
  title: "Why does it say my roles do not allow this?",
  summary: "You don't hold a role this step needs",
  keywords: ["forbidden", "not allowed", "roles do not allow", "permission", "role", "needed role"],
  audience: "everyone",
  answers: ["Forbidden"],
  body: [
    {
      kind: "p",
      text: "The site's rules name the roles that may take each step, such as an area authority approving or an issuer issuing. You don't hold any role this step needs. The refusal names the role it needs.",
    },
    {
      kind: "p",
      text: (ctx) =>
        `Some steps belong to one person. Only the holder offers or withdraws a handover, and only the person offered can accept it. Taking another person's permit off an isolation needs the ${role(ctx, "area-authority")} role.`,
    },
    {
      kind: "p",
      text: "Being a site admin is not enough on its own. The admin stands in only for recording gas tests, the isolation authority's steps (define, plan, lock, verify, remove), and closing and reopening areas. Approving, issuing, confirming a control, overriding and every other step need the role itself.",
    },
    {
      kind: "steps",
      items: [
        (ctx) => `If the step should be yours, ask ${aRole(ctx, "site-admin")} to give you the role.`,
        "Until then, someone who holds the role takes the step, signing as themselves.",
      ],
    },
    {
      kind: "note",
      text: "Never sign under someone else's name or let someone use yours.",
    },
    { kind: "who", roles: ["site-admin"], text: "Give roles." },
    { kind: "links", articles: ["who-can-fix-this", "roles-and-training"] },
  ],
};

export const invalidTransition: Article = {
  id: "invalid-transition",
  kind: "faq",
  title: "Why is this step not allowed in the permit's current state?",
  summary: "Each step can be taken only from certain states",
  keywords: ["state", "not allowed", "current state", "cancel", "reject", "close", "expired", "resume", "handover", "already"],
  audience: "everyone",
  answers: ["InvalidTransition"],
  body: [
    {
      kind: "p",
      text: "Each step can be taken only from certain states. Someone may have taken a step since your screen last updated; the permit page shows its state now.",
    },
    {
      kind: "p",
      text: "Request is taken on a draft. Approve and Reject are taken on a requested permit: a requested permit is rejected by an area authority, not cancelled. Only a draft or an approved permit can be cancelled. Once work has started, it is stopped with Suspend or finished with Complete work.",
    },
    {
      kind: "p",
      text: "Issue is taken on an approved permit, and Resume on a suspended one, both only before the permit's time ends. A permit first suspended under an emergency override before it was approved must be approved by an area authority before it can be resumed.",
    },
    {
      kind: "p",
      text: "Close is taken once the work is complete, or once the permit has expired. An expired permit still holds its space and its isolations, and it must still be closed by an area authority after the area is inspected.",
    },
    {
      kind: "p",
      text: "Hand over, Accept handover and Withdraw are taken on an active or suspended permit. Only one offer can wait at a time, you can't offer a permit to yourself, and accepting or withdrawing needs an offer waiting. An offer ends by itself when the permit completes, expires or is overridden.",
    },
    { kind: "links", articles: ["running-work", "approving-and-issuing"] },
  ],
};

export const blocked: Article = {
  id: "blocked",
  kind: "faq",
  title: "Why does it say the safety check blocks this?",
  summary: "Permo checked the work when you signed and the answer was not allowed",
  keywords: ["blocked", "safety check", "not allowed", "red", "approve refused", "issue refused", "resume refused"],
  audience: "everyone",
  answers: ["Blocked"],
  body: [
    {
      kind: "p",
      text: "Permo checked the work against everything else on site when you signed, and the answer was not allowed. The step was refused and nothing changed: a refused approval leaves the permit requested.",
    },
    {
      kind: "p",
      text: "The lines above list the reasons, such as a clash with other work, a closed area, unsafe air or a locked-out system. Choose Why? on a reason to see what it means and who can clear it.",
    },
    {
      kind: "p",
      text: "An approved permit that is no longer allowed is marked blocked, and Issue is refused until the cause is cleared. When the cause is gone, take the step again: Permo checks afresh every time.",
    },
    { kind: "links", articles: ["why-red", "approving-and-issuing", "who-can-fix-this"] },
  ],
};

export const controlsNotConfirmed: Article = {
  id: "controls-not-confirmed",
  kind: "faq",
  title: "Why does it say the controls are not all confirmed?",
  summary: "A control the work needs is not confirmed, or its confirmation ran out",
  keywords: ["controls", "control", "confirm", "not confirmed", "fire watch", "barrier", "gas test", "issue refused"],
  audience: "everyone",
  answers: ["ControlsNotConfirmed"],
  body: [
    {
      kind: "p",
      text: "The work needs controls, and at least one is not confirmed, or its confirmation has run out. Issue and Resume are refused until every control is confirmed and still counts.",
    },
    {
      kind: "p",
      text: (ctx) =>
        `Each control is confirmed by the role the site's rules name for it: for example ${aRole(ctx, "fire-watch")} confirms the fire watch. Some controls count only for a set time; after that they must be confirmed again.`,
    },
    {
      kind: "p",
      text: "A gas test control is not confirmed by a signature. It counts only while a passing gas test covers every room of the work. A floor's test never counts for it, and work drawn partly outside the mapped rooms can never be covered.",
    },
    {
      kind: "steps",
      items: [
        "Open the permit and look at its controls: each shows whether it is confirmed and until when.",
        "Ask the person who holds the role for each missing control to confirm it. For a gas test, a gas tester records a passing test of each room not covered.",
        "Then take the step again.",
      ],
    },
    { kind: "links", articles: ["approving-and-issuing", "gas-tests"] },
  ],
};

export const evidenceLinked: Article = {
  id: "evidence-linked",
  kind: "faq",
  title: "Why can't I confirm the gas test control?",
  summary: "It is confirmed by a passing gas test, not by a signature",
  keywords: ["gas test control", "confirm", "evidence", "gas test", "signature"],
  audience: "everyone",
  answers: ["EvidenceLinked"],
  body: [
    {
      kind: "p",
      text: "This control is confirmed by a passing gas test, not by anyone's signature. It counts while a passing gas test of every room of the work still counts.",
    },
    {
      kind: "p",
      text: (ctx) =>
        `${ARole(ctx, "gas-tester")} records a complete passing test of each room of the work. The permit lists the rooms covered and the rooms not covered. A floor's test never counts for it.`,
    },
    { kind: "who", roles: ["gas-tester", "site-admin"], text: "Record gas tests." },
    { kind: "links", articles: ["gas-tests"] },
  ],
};
