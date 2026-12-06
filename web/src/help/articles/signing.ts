// Restates: SR-SIG-001 (signable commands need a signature; the statement
// shown is recorded; a changed statement is StatementMismatch; a password
// confirmation older than 120 s is ReauthenticationStale; refusals are
// recorded), SR-SIG-002 (you re-enter your own password; a signing ticket is
// single-use, bound to you, valid 120 s), SR-SRV-011 (5 wrong passwords in
// 15 minutes block that account's signing for a while), SR-ISO-005 and
// SR-GAS-004 (reports are never refused but still signed); platform design
// §9 (a signature is an audited event), §15.7; help spec §4 (never sign
// under someone else's name); docs/operations.md "A lost isolation" and
// "Reporting gas" (someone who can't sign stops the work by other means);
// web/src/copy.ts copy.sign, copy.create.intro, copy.areas.intro.

import type { Article } from "../model";

export const signing: Article = {
  id: "signing",
  kind: "guide",
  title: "Signing",
  summary: "What a signature means, re-entering your password, and what happens when it is refused",
  keywords: ["sign", "statement", "password", "re-enter", "confirm", "too many attempts", "statement changed", "expired confirmation"],
  audience: "everyone",
  body: [
    {
      kind: "p",
      text: "Permit steps, confirming a control, an emergency override, isolation steps, gas tests and reports, and training records are all signed. Your signature says that you, in person, confirm the statement you read. It is recorded in the site log with the statement's version and the time.",
    },
    {
      kind: "steps",
      items: [
        "Read the statement in full.",
        "Tick \"I have read this statement\" and choose Continue.",
        "Enter your own password and choose Sign.",
        "Read the outcome: done, or refused with the reasons.",
      ],
    },
    {
      kind: "p",
      text: "The password confirmation lasts two minutes and counts once. If you wait too long, enter it again. After five wrong passwords in 15 minutes, signing is blocked for your account for a while; the message says how long. If the statement changed while you were reading it, read it again and sign the new one.",
    },
    {
      kind: "p",
      text: "A refused step is recorded too, with the reason. The server decides every step when it is signed, so a button you see is not a promise. Choose Why? beside a refusal to see what it means and who can fix the cause.",
    },
    {
      kind: "note",
      text: "Sign only as yourself. Never sign under someone else's name or let someone use yours. If you can't sign and work must stop, stop it by other means and tell the person in charge.",
    },
    {
      kind: "p",
      text: "Some actions are recorded but not signed: creating a permit, closing or reopening an area, and a check from Check here.",
    },
    { kind: "links", articles: ["approving-and-issuing", "running-work"] },
  ],
};
