// One help article's body, in plain blocks. Text that names site data is
// filled from the `HelpContext`. Ink only: help never uses a safety colour.

import { Link } from "react-router";

import { copy } from "../copy";
import { articleById } from "./articles";
import type { HelpContext } from "./context";
import { textOf, type Article, type Block } from "./model";

function BlockView({
  block,
  ctx,
  articleHref,
}: {
  block: Block;
  ctx: HelpContext;
  articleHref?: (id: string) => string;
}) {
  switch (block.kind) {
    case "p":
      return <p>{textOf(block.text, ctx)}</p>;
    case "steps":
      return (
        <ol className="grid list-decimal gap-1.5 pl-5">
          {block.items.map((item, i) => (
            <li key={i}>{textOf(item, ctx)}</li>
          ))}
        </ol>
      );
    case "who":
      return (
        <div className="grid gap-0.5 rounded-xl bg-tile px-3 py-2.5">
          <p>
            <span className="font-semibold">{copy.help.whoCanDoThis}</span> {block.roles.map(ctx.roleName).join(", ")}
          </p>
          {block.text !== undefined && <p>{textOf(block.text, ctx)}</p>}
        </div>
      );
    case "note":
      return <p className="border-l-4 border-hairline pl-3 text-muted-foreground">{textOf(block.text, ctx)}</p>;
    case "links": {
      // Related articles link only where the help pages have routes.
      if (articleHref === undefined) return null;
      const linked = block.articles.flatMap((id) => {
        const a = articleById(id);
        return a === undefined ? [] : [a];
      });
      return (
        <ul className="grid gap-1">
          {linked.map((a) => (
            <li key={a.id}>
              <Link
                to={articleHref(a.id)}
                className="rounded-md font-semibold text-primary underline-offset-4 outline-none hover:underline focus-visible:ring-[3px] focus-visible:ring-ring"
              >
                {a.title}
              </Link>
            </li>
          ))}
        </ul>
      );
    }
  }
}

export function ArticleBody({
  article,
  ctx,
  articleHref,
}: {
  article: Article;
  ctx: HelpContext;
  /** Where an article lives, once the help pages have routes; related links show only with it. */
  articleHref?: (id: string) => string;
}) {
  return (
    <div className="grid gap-3 text-sm leading-relaxed">
      {article.body.map((block, i) => (
        <BlockView key={i} block={block} ctx={ctx} articleHref={articleHref} />
      ))}
    </div>
  );
}
