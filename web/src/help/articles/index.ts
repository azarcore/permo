import type { Article } from "../model";
import { approvingAndIssuing } from "./approving-and-issuing";
import { areas } from "./areas";
import { checkHere } from "./check-here";
import { emergencyOverride } from "./emergency-override";
import { gasTests } from "./gas-tests";
import { gettingAround } from "./getting-around";
import { isolations } from "./isolations";
import { peopleAndTraining } from "./people-and-training";
import { requestingAPermit } from "./requesting-a-permit";
import { rolesAndTraining } from "./roles-and-training";
import { runningWork } from "./running-work";
import { signing } from "./signing";
import { usingHelp } from "./using-help";

// Replaced by the real `generic` FAQ in a later task.
const genericPlaceholder: Article = {
  id: "generic",
  kind: "faq",
  title: "Why did Permo refuse this?",
  summary: "What to do when a step is refused",
  keywords: ["refused", "why"],
  audience: "everyone",
  answers: ["generic"],
  body: [
    {
      kind: "p",
      text: "Permo refused this step. The lines above say why. A site admin can explain the rule that applies.",
    },
  ],
};

/** The guide, one article per job, in the order a newcomer meets them. */
const GUIDE: readonly Article[] = [
  gettingAround,
  rolesAndTraining,
  requestingAPermit,
  approvingAndIssuing,
  signing,
  runningWork,
  checkHere,
  areas,
  isolations,
  gasTests,
  peopleAndTraining,
  emergencyOverride,
  usingHelp,
];

export const ARTICLES: readonly Article[] = [...GUIDE, genericPlaceholder];

export function articleById(id: string): Article | undefined {
  return ARTICLES.find((a) => a.id === id);
}

/** The FAQ for a help key; an unknown key gets the generic answer. */
export function answerFor(key: string): Article {
  return (
    ARTICLES.find((a) => a.kind === "faq" && a.answers?.includes(key)) ??
    ARTICLES.find((a) => a.id === "generic") ??
    genericPlaceholder
  );
}
