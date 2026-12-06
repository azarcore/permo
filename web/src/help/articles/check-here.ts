// Restates: docs/web-ui.md "What the screens show" (Check here: one word,
// the first reason, the rest behind Why; "Air here" with "Clear until" and
// Report gas; "Locked out here" with Report lost isolation; the fixed order),
// "On a phone"; platform design §15.8 (an explicit check from Check here is
// recorded), §7.2/§7.3 verdict lattice; SR-WEB-001 (not current is grey,
// never a verdict), SR-ISO-005 (anyone with a role may report a lost
// isolation, never refused, signed), SR-GAS-004 (anyone with a role may
// report gas, never refused, signed), SR-GAS-003 (only a complete pass
// clears), SR-GAS-013 (a floor marking above the room); web/src/copy.ts
// copy.check, copy.phone.

import type { Article } from "../model";

export const checkHere: Article = {
  id: "check-here",
  kind: "guide",
  title: "Check here",
  summary: "Is the place where you stand clear for your work right now: yes, with controls, or no",
  keywords: ["check here", "phone", "where i am", "can i work", "here", "yes", "no", "clear until", "air here", "locked out here", "report gas", "report lost"],
  audience: "everyone",
  screens: ["check"],
  body: [
    {
      kind: "p",
      text: "Check here answers one question before you start: can I do this work, here, right now? It is made for a phone.",
    },
    {
      kind: "steps",
      items: [
        "Pick the space where you are.",
        "Pick the work you are about to do.",
        "Read the answer, and choose Why for the reasons.",
      ],
    },
    {
      kind: "p",
      text: "\"Yes.\" means nothing stops this work here now. \"Yes, with controls.\" means it may go ahead only once the listed controls are in place. \"No.\" means not here, not now: the first reason is shown, and the rest are behind Why. \"Not current\" means Permo has no up-to-date answer: treat it as no and check again.",
    },
    {
      kind: "p",
      text: "The server gives the answer, and the check is recorded in the site log. Things can change after you check. If they do, the screen says so: check again before you carry on.",
    },
    {
      kind: "p",
      text: "Under the answer, Air here shows the air of each room in the space: never tested, clear until a time, test expired, or unsafe air. \"Clear until\" is when the last passing gas test stops counting. It also shows an unsafe marking on the floor or site above the room. Choose Report gas if you smell, see or measure gas.",
    },
    {
      kind: "p",
      text: "Locked out here lists the systems in this space held by an isolation. If an isolation can't be relied on (a lock or tag missing, a breaker found closed, a valve found open), choose Report lost isolation. Once one is reported lost, stop work on those systems.",
    },
    {
      kind: "note",
      text: "Anyone with a role at the site can report gas or a lost isolation, with or without current training. The report is never refused, but it is signed with your password.",
    },
    { kind: "links", articles: ["gas-tests", "isolations", "getting-around"] },
  ],
};
