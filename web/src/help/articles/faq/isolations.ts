// FAQ: isolation refusals.
// Restates: isolations design §5.1 (systems, points; a system must have a
// point and a space it serves), §5.2 (certificate lifecycle: plan, lock
// each point, applied, verified, removed; lost), §5.3 (permits join);
// SR-ISO-001 (Issue, Resume and the override need every isolated system
// under a verified certificate the permit joined; applied, or verified but
// not joined, does not count: IsolationNotVerified), SR-ISO-002 (a lost
// report suspends joined work; Issue, Resume and override refused while
// joined to a lost certificate: JoinedToLostIsolation), SR-ISO-004 (remove
// refused while any permit is joined, an expired one included:
// PermitsJoined; closed, cancelled or rejected permits leave), SR-ISO-006
// (types that require an isolated system: IsolationRequired), SR-ISO-003
// (a system is held from its first locked point; SystemHeld); permo-server
// openapi join (holder only: NotHolder; certificate Verified:
// CertificateState; covering a needed isolated system: NotCovered; permit
// not closed, cancelled, rejected or expired: JoinNotAllowed) and leave
// (holder or area authority; draft, requested, approved or awaiting close;
// a lost certificate in any state: LeaveNotAllowed; NotJoined); runtime
// `NotHolder` (the holder's own lock); SR-CMP-004 (the admin stands in for
// the isolation authority); web/src/copy.ts copy.outcome.errors / hints for
// these names.

import type { Article } from "../../model";
import { ARole, aRole } from "./words";

export const isolationNotVerified: Article = {
  id: "isolation-not-verified",
  kind: "faq",
  title: "Why does it say a system is not under a verified isolation?",
  summary: "Work that needs a system dead waits for a verified isolation the permit has joined",
  keywords: ["isolation", "not verified", "isolation missing", "join", "lockout", "dead", "issue refused", "resume refused"],
  audience: "everyone",
  answers: ["IsolationNotVerified"],
  body: [
    {
      kind: "p",
      text: "This work needs a system isolated (made dead), and the system is not under a verified isolation that this permit has joined. An isolation that is only planned or applied doesn't count, and nor does a verified one the permit hasn't joined. Issue, Resume and an emergency override are refused until every such system is covered.",
    },
    {
      kind: "steps",
      items: [
        (ctx) => `${ARole(ctx, "isolation-authority")} plans an isolation of the system, locks every point and verifies it.`,
        "The permit holder joins the permit to the verified isolation.",
        "Then take the step again.",
      ],
    },
    {
      kind: "note",
      text: "An emergency override never covers a missing isolation.",
    },
    {
      kind: "who",
      roles: ["isolation-authority", "site-admin"],
      text: "Plan, lock and verify an isolation.",
    },
    { kind: "links", articles: ["isolations"] },
  ],
};

export const joinedToLostIsolation: Article = {
  id: "joined-to-lost-isolation",
  kind: "faq",
  title: "Why is this refused while the permit is joined to a lost isolation?",
  summary: "A lost isolation can't be relied on: move to a fresh verified one",
  keywords: ["lost isolation", "lost", "isolation", "resume refused", "join", "leave", "fresh isolation"],
  audience: "everyone",
  answers: ["JoinedToLostIsolation"],
  body: [
    {
      kind: "p",
      text: "This permit is joined to an isolation someone reported lost, so its systems can't be relied on as dead. Issue, Resume and an emergency override are refused while the permit stays joined to it. An emergency override never covers a lost isolation.",
    },
    {
      kind: "steps",
      items: [
        "Make the plant safe on site.",
        (ctx) => `${ARole(ctx, "isolation-authority")} plans, locks and verifies a fresh isolation of the same systems.`,
        (ctx) =>
          `The holder, or ${aRole(ctx, "area-authority")}, takes the permit off the lost isolation. A lost isolation can be left at any time.`,
        "The holder joins the permit to the fresh isolation.",
        (ctx) => `${ARole(ctx, "issuer")} then resumes or issues the permit.`,
      ],
    },
    {
      kind: "who",
      roles: ["isolation-authority", "site-admin"],
      text: "Plan, lock and verify the fresh isolation.",
    },
    { kind: "links", articles: ["isolations", "running-work"] },
  ],
};

export const notHolder: Article = {
  id: "not-holder",
  kind: "faq",
  title: "Why can only the permit holder do this?",
  summary: "Joining a permit to an isolation is the holder's own step",
  keywords: ["holder", "not holder", "join", "isolation", "personal lock"],
  audience: "everyone",
  answers: ["NotHolder"],
  body: [
    {
      kind: "p",
      text: "Only the permit holder can join the permit to an isolation. It is the holder's own lock on the work: by joining, the person in charge of the work says it relies on that isolation.",
    },
    {
      kind: "p",
      text: "The permit page shows who the holder is. Ask them to join it.",
    },
    { kind: "links", articles: ["isolations"] },
  ],
};

export const isolationRequired: Article = {
  id: "isolation-required",
  kind: "faq",
  title: "Why must this permit name a system to isolate?",
  summary: "Some permit types need at least one system isolated before they can be requested",
  keywords: ["isolation required", "system", "isolated", "request refused", "electrical", "gas line"],
  audience: ["requester"],
  answers: ["IsolationRequired"],
  body: [
    {
      kind: "p",
      text: "This permit type needs at least one system the work makes dead (isolated) before it can be requested. This permit names none.",
    },
    {
      kind: "steps",
      items: [
        "Create a new permit of this type and name each system the work needs isolated.",
        "Cancel the draft you no longer need.",
        (ctx) => `If the system is not listed, ask ${aRole(ctx, "isolation-authority")} to define it.`,
      ],
    },
    { kind: "links", articles: ["requesting-a-permit", "isolations"] },
  ],
};

export const joinOrLeaveRefused: Article = {
  id: "join-or-leave-refused",
  kind: "faq",
  title: "Why can't this permit join or leave this isolation?",
  summary: "When a permit may join or leave an isolation",
  keywords: ["join", "leave", "isolation", "not covered", "not joined", "ended", "under way"],
  audience: "everyone",
  answers: ["JoinNotAllowed", "NotCovered", "NotJoined", "LeaveNotAllowed"],
  body: [
    {
      kind: "p",
      text: "Joining: the isolation must be verified and must cover a system this permit needs isolated. A permit that has ended (closed, cancelled, rejected or expired) can't join an isolation.",
    },
    {
      kind: "p",
      text: "Leaving: a permit can leave before its work starts or once the work is complete, but not while it is active or suspended, so the crew stays protected. An expired permit keeps its isolations until it is closed. A lost isolation can be left at any time. A permit can only leave an isolation it has joined.",
    },
    {
      kind: "p",
      text: (ctx) =>
        `The holder joins and leaves for their own permit; ${aRole(ctx, "area-authority")} can also take a permit off an isolation. Closing, cancelling or rejecting a permit leaves its isolations by itself.`,
    },
    { kind: "links", articles: ["isolations"] },
  ],
};

export const isolationInUse: Article = {
  id: "isolation-in-use",
  kind: "faq",
  title: "Why can't I change this isolation or system?",
  summary: "Steps refused because of the isolation's state, joined permits, or a system in use",
  keywords: ["isolation", "system", "remove", "retire", "retired", "held", "permits joined", "state", "verify", "lock"],
  audience: ["isolation-authority", "site-admin"],
  answers: ["CertificateState", "PermitsJoined", "SystemHeld", "SystemRetired"],
  body: [
    {
      kind: "p",
      text: "Each isolation step follows the one before: plan, lock every point, verify, then remove. A step not allowed in the isolation's current state is refused; the isolation's page shows where it is.",
    },
    {
      kind: "p",
      text: "An isolation can't be removed while any permit is joined to it, an expired permit included. Every permit must leave it first.",
    },
    {
      kind: "p",
      text: "A system locked out under an isolation can't be changed or retired until the isolation is removed. A retired system can't be used again.",
    },
    {
      kind: "who",
      roles: ["isolation-authority", "site-admin"],
      text: "Plan, lock, verify and remove isolations, and define or retire systems.",
    },
    { kind: "links", articles: ["isolations"] },
  ],
};
