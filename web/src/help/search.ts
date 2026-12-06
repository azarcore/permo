// On-device search over the article list: no dependency, no request.
// Tokenise, expand with a small synonym table, score title > keywords >
// summary > body, and match prefixes of three or more letters.

import type { HelpContext } from "./context";
import { textOf, type Article, type Block } from "./model";

/** "Can't ISSUE" -> ["cant", "issue"]. */
export function normalise(q: string): string[] {
  return q
    .toLowerCase()
    .replace(/['’]/g, "")
    .split(/[^a-z0-9]+/)
    .filter((t) => t !== "");
}

/** Words that mean the same in the safety talk of a site (one group each). */
const SYNONYMS: readonly (readonly string[])[] = [
  ["issue", "start", "activate"],
  ["lapsed", "expired", "out of date"],
  ["red", "blocked", "stopped", "refused"],
  ["gas", "air", "atmosphere"],
  ["lock", "isolation", "lockout"],
  ["sign", "signature"],
  ["hand over", "handover"],
  ["training", "course", "competency"],
];

/** Every single-word synonym of a token, and the token itself. */
function expand(tokens: string[]): string[][] {
  const phrases = SYNONYMS.map((g) => g.map(normalise));
  return tokens.map((t) => {
    const out = new Set([t]);
    for (const group of phrases) {
      if (group.some((p) => p.length === 1 && p[0] === t)) {
        for (const p of group) for (const w of p) out.add(w);
      }
    }
    return [...out];
  });
}

function blockText(b: Block, ctx: HelpContext): string[] {
  switch (b.kind) {
    case "p":
    case "note":
      return [textOf(b.text, ctx)];
    case "steps":
      return b.items.map((i) => textOf(i, ctx));
    case "who":
      return b.text ? [textOf(b.text, ctx)] : [];
    case "links":
      return [];
  }
}

function matches(words: string[], term: string): boolean {
  return words.some((w) => w === term || (term.length >= 3 && w.startsWith(term)));
}

const MAX_TOKENS = 12;

export function searchArticles(q: string, articles: readonly Article[], ctx: HelpContext): Article[] {
  // A pasted wall of text is trimmed to its first words, not an error.
  const groups = expand(normalise(q).slice(0, MAX_TOKENS));
  if (groups.length === 0) return [];
  const scored: { article: Article; score: number; order: number }[] = [];
  articles.forEach((article, order) => {
    const fields: [string[], number][] = [
      [normalise(article.title), 5],
      [article.keywords.flatMap(normalise), 3],
      [normalise(article.summary), 2],
      [article.body.flatMap((b) => blockText(b, ctx)).flatMap(normalise), 1],
    ];
    let score = 0;
    for (const terms of groups) {
      let best = 0;
      for (const [words, weight] of fields) {
        if (weight > best && terms.some((t) => matches(words, t))) best = weight;
      }
      score += best;
    }
    if (score > 0) scored.push({ article, score, order });
  });
  return scored.sort((a, b) => b.score - a.score || a.order - b.order).map((s) => s.article);
}
