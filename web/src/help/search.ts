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

/** Words and phrases that mean the same in the safety talk of a site (one group each). */
const SYNONYM_PHRASES: readonly (readonly string[])[] = [
  ["issue", "start", "activate"],
  ["lapsed", "expired", "out of date"],
  ["red", "blocked", "stopped", "refused"],
  ["gas", "air", "atmosphere"],
  ["lock", "isolation", "lockout"],
  ["sign", "signature"],
  ["hand over", "handover"],
  ["training", "course", "competency"],
];

/** The table as token sequences: a phrase stays whole, never split into words. */
const SYNONYMS: readonly (readonly string[][])[] = SYNONYM_PHRASES.map((g) => g.map(normalise));

/**
 * The query as units; a unit is the alternatives (each a token sequence) any
 * one of which satisfies it. A word or phrase of a synonym group (the longest
 * that fits at that point) becomes the whole group.
 */
function expand(tokens: string[]): string[][][] {
  const units: string[][][] = [];
  for (let i = 0; i < tokens.length; ) {
    let bestLen = 0;
    let bestGroup: readonly string[][] | undefined;
    for (const group of SYNONYMS) {
      for (const phrase of group) {
        const fits = phrase.length > bestLen && phrase.every((w, k) => tokens[i + k] === w);
        if (fits) {
          bestLen = phrase.length;
          bestGroup = group;
        }
      }
    }
    units.push(bestGroup ? [...bestGroup] : [[tokens[i] as string]]);
    i += bestGroup ? bestLen : 1;
  }
  return units;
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

/** A single word matches exactly or by prefix (3+ letters); a phrase as adjacent words. */
function matches(words: string[], alt: readonly string[]): boolean {
  if (alt.length === 1) {
    const term = alt[0] as string;
    return words.some((w) => w === term || (term.length >= 3 && w.startsWith(term)));
  }
  for (let i = 0; i + alt.length <= words.length; i++) {
    if (alt.every((w, k) => words[i + k] === w)) return true;
  }
  return false;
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
        if (weight > best && terms.some((alt) => matches(words, alt))) best = weight;
      }
      score += best;
    }
    if (score > 0) scored.push({ article, score, order });
  });
  return scored.sort((a, b) => b.score - a.score || a.order - b.order).map((s) => s.article);
}
