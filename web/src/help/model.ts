// The shape of a help article. Articles are plain typed data; text that names
// site data is a function of the `HelpContext` so names are the site's own.

import type { HelpContext } from "./context";

/** Role ids whose work the article is, or everyone. */
export type Audience = "everyone" | readonly string[];

export type ScreenId =
  | "sites"
  | "overview"
  | "map"
  | "permits"
  | "permit"
  | "check"
  | "overrides"
  | "me"
  | "areas"
  | "isolations"
  | "gas"
  | "people"
  | "help";

export type Text = string | ((ctx: HelpContext) => string);

export type Block =
  | { kind: "p"; text: Text }
  | { kind: "steps"; items: Text[] }
  | { kind: "who"; roles: readonly string[]; text?: Text } // "Who can do this: …"
  | { kind: "note"; text: Text }
  | { kind: "links"; articles: readonly string[] };

export interface Article {
  id: string;
  kind: "guide" | "faq";
  title: string;
  summary: string;
  keywords: readonly string[];
  audience: Audience;
  /** Guide articles that are a screen's help. */
  screens?: readonly ScreenId[];
  /** Help keys this FAQ answers (error names, reason families, fixed keys). */
  answers?: readonly string[];
  body: readonly Block[];
}

export function textOf(t: Text, ctx: HelpContext): string {
  return typeof t === "function" ? t(ctx) : t;
}
