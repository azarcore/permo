// Restates: help design (docs/design/2026-12-06-permo-help-design.md)
// §4 (help never suggests a way around a safety check; it says who can fix
// the cause), §7.2 (on-device search), §7.3 (Help screen, Your jobs, the
// per-screen Help link, Why? links), §7.7.4 (an unknown refusal gets a safe
// generic answer); docs/web-ui.md "The UI never decides safety". Adds no
// safety rule.

import type { Article } from "../model";

export const usingHelp: Article = {
  id: "using-help",
  kind: "guide",
  title: "Using help",
  summary: "Searching help, your jobs, the Help link on each screen, and Why? beside a refusal",
  keywords: ["help", "search", "faq", "question", "why", "guide", "how do i", "stuck", "ask"],
  audience: "everyone",
  screens: ["help"],
  body: [
    {
      kind: "p",
      text: "Help is in the menu on every screen of a site. Search it in plain words, such as \"cant issue\", \"expired\" or \"unsafe floor\". The search runs on your device and answers as you type.",
    },
    {
      kind: "p",
      text: "Your jobs lists the guides for the roles you hold here first. Below are all the guides, one per job, and then the questions people ask most.",
    },
    {
      kind: "p",
      text: "Each screen has a small Help link in its header that opens the guide for that screen. Beside a refused step, a reason on the map, a blocked step on a permit or a Check here answer, Why? opens the answer over the screen: the facts of your case first, then what it means, who can fix it and what to do next. Open in Help, at the bottom of that answer, opens the same answer as a full page.",
    },
    {
      kind: "note",
      text: "Help explains the rules; it does not decide anything. The server decides every step when it is signed. Help never shows a way around a safety check. If an answer does not fit your case, ask a site admin.",
    },
    { kind: "links", articles: ["getting-around", "roles-and-training"] },
  ],
};
