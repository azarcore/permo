// Every screen's header: a small eyebrow, the title (weight 800, tight
// tracking, spec §2b), a one-line subtitle, and the screen's actions on the
// right (wrapping under on a phone).

import type { ReactNode } from "react";
import { Link, useParams } from "react-router";

import { cn } from "@/lib/utils";

import { copy } from "../copy";
import { articleForScreen } from "../help/articles";
import type { ScreenId } from "../help/model";
import { paths } from "./paths";

/** A small, quiet link to the guide article for this screen (ink, never a verdict colour). */
function HelpLink({ screen }: { screen: ScreenId }) {
  const { site } = useParams();
  const article = articleForScreen(screen);
  if (site === undefined || article === undefined) return null;
  return (
    <Link
      to={paths.helpArticle(site, article.id)}
      className="help-link inline-flex min-h-11 min-w-11 items-center justify-center rounded-md px-1.5 text-sm font-semibold text-muted-foreground underline-offset-4 outline-none hover:text-foreground hover:underline focus-visible:ring-[3px] focus-visible:ring-ring md:min-h-8 md:min-w-0"
    >
      {copy.help.link}
    </Link>
  );
}

export function PageHeader({
  title,
  subtitle,
  actions,
  eyebrow,
  titleId,
  help,
  className,
}: {
  /** The h1's content (text, or a sentence with controls, as on the map). */
  title: ReactNode;
  subtitle?: ReactNode;
  actions?: ReactNode;
  eyebrow?: ReactNode;
  titleId?: string;
  /** The screen whose guide article the header links to (inside a site only). */
  help?: ScreenId;
  className?: string;
}) {
  return (
    <header className={cn("flex flex-wrap items-end justify-between gap-x-6 gap-y-4", className)}>
      <div className="grid min-w-0 gap-1.5">
        {eyebrow !== undefined && (
          <p className="text-sm font-semibold text-muted-foreground">{eyebrow}</p>
        )}
        <h1
          id={titleId}
          className="text-2xl leading-tight font-extrabold tracking-[-0.02em] text-balance md:text-[1.75rem]"
        >
          {title}
        </h1>
        {subtitle !== undefined && <p className="text-sm text-muted-foreground">{subtitle}</p>}
      </div>
      {(actions !== undefined || help !== undefined) && (
        <div className="flex flex-wrap items-center gap-2">
          {actions}
          {help !== undefined && <HelpLink screen={help} />}
        </div>
      )}
    </header>
  );
}
