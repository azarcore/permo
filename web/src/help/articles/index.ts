import type { Article } from "../model";
import { gettingAround } from "./getting-around";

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

export const ARTICLES: readonly Article[] = [gettingAround, genericPlaceholder];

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
