// The help sheet a "Why?" link opens over the current screen: the lines the
// screen already shows (passed in verbatim, never re-derived), then the help
// answer for the line's key. A bottom sheet on a phone, a side sheet on a
// desktop; a dialog that returns focus to its trigger when it closes.

import { XIcon } from "lucide-react";
import { useId, type ReactElement } from "react";
import { Link } from "react-router";

import { Sheet, SheetClose, SheetContent, SheetTitle, SheetTrigger } from "@/components/ui/sheet";
import { cn } from "@/lib/utils";

import { PHONE, useMediaQuery } from "../app/useMediaQuery";
import { copy } from "../copy";
import { ArticleBody } from "./ArticleBody";
import { answerFor } from "./articles";
import { useHelpContext } from "./context";

export interface HelpSheetProps {
  site: string;
  /** An error name, a reason family or a fixed key; an unknown key opens the generic answer. */
  helpKey: string;
  /** The lines the screen shows for this case, verbatim. */
  facts: readonly string[];
  /** Where an article lives, once the help pages have routes ("Open in Help" shows only with it). */
  articleHref?: (id: string) => string;
}

/** The sheet, opened by `children` (its trigger). */
export function HelpSheet({ children, ...props }: HelpSheetProps & { children: ReactElement }) {
  const phone = useMediaQuery(PHONE);
  return (
    <Sheet>
      <SheetTrigger asChild>{children}</SheetTrigger>
      <SheetContent
        side={phone ? "bottom" : "right"}
        showCloseButton={false}
        aria-describedby={undefined}
        className={cn(
          "help-sheet gap-0 overflow-y-auto overscroll-contain",
          phone ? "max-h-[85dvh] rounded-t-2xl" : "w-full sm:max-w-md",
        )}
      >
        <HelpSheetBody {...props} />
      </SheetContent>
    </Sheet>
  );
}

/** Mounted only while open: the site's names are read then, from queries the app already makes. */
function HelpSheetBody({ site, helpKey, facts, articleHref }: HelpSheetProps) {
  const ctx = useHelpContext(site);
  const article = answerFor(helpKey);
  const factsId = useId();
  return (
    <>
      <div className="flex items-center justify-between gap-2 border-b border-hairline py-1 pr-1 pl-4">
        <SheetTitle className="text-xs font-bold tracking-[0.08em] text-muted-foreground uppercase">
          {copy.help.sheetTitle}
        </SheetTitle>
        <SheetClose className="grid size-11 shrink-0 place-items-center rounded-md outline-none hover:bg-muted focus-visible:ring-[3px] focus-visible:ring-ring">
          <XIcon aria-hidden="true" className="size-4" />
          <span className="sr-only">{copy.help.close}</span>
        </SheetClose>
      </div>
      <div className="grid gap-4 p-4 pb-6">
        {facts.length > 0 && (
          <section className="grid gap-1.5 rounded-xl border border-hairline px-3 py-2.5" aria-labelledby={factsId}>
            <h3 id={factsId} className="text-xs font-semibold text-muted-foreground">
              {copy.help.facts}
            </h3>
            <ul className="grid gap-1 text-sm font-semibold" aria-labelledby={factsId}>
              {facts.map((f, i) => (
                <li key={i} className="[overflow-wrap:anywhere]">
                  {f}
                </li>
              ))}
            </ul>
          </section>
        )}
        <h3 className="text-base leading-snug font-extrabold tracking-[-0.01em]">{article.title}</h3>
        <ArticleBody article={article} ctx={ctx} articleHref={articleHref} />
        {articleHref !== undefined && (
          <Link
            to={articleHref(article.id)}
            className="justify-self-start rounded-md text-sm font-semibold text-primary underline-offset-4 outline-none hover:underline focus-visible:ring-[3px] focus-visible:ring-ring"
          >
            {copy.help.openInHelp}
          </Link>
        )}
      </div>
    </>
  );
}
