import type { Article, ScreenId } from "../model";
import { approvingAndIssuing } from "./approving-and-issuing";
import { areas } from "./areas";
import { checkHere } from "./check-here";
import { emergencyOverride } from "./emergency-override";
import { FAQ, generic } from "./faq";
import { gasTests } from "./gas-tests";
import { gettingAround } from "./getting-around";
import { isolations } from "./isolations";
import { peopleAndTraining } from "./people-and-training";
import { requestingAPermit } from "./requesting-a-permit";
import { rolesAndTraining } from "./roles-and-training";
import { runningWork } from "./running-work";
import { signing } from "./signing";
import { usingHelp } from "./using-help";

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

export const ARTICLES: readonly Article[] = [...GUIDE, ...FAQ];

export function articleById(id: string): Article | undefined {
  return ARTICLES.find((a) => a.id === id);
}

/** The guide article that is a screen's help. */
export function articleForScreen(screen: ScreenId): Article | undefined {
  return ARTICLES.find((a) => a.kind === "guide" && a.screens?.includes(screen));
}

/** The FAQ for a help key; an unknown key gets the generic answer. */
export function answerFor(key: string): Article {
  return (
    ARTICLES.find((a) => a.kind === "faq" && a.answers?.includes(key)) ?? generic
  );
}
