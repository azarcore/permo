// Every screen's header: a small eyebrow, the title (weight 800, tight
// tracking, spec §2b), a one-line subtitle, and the screen's actions on the
// right (wrapping under on a phone).

import type { ReactNode } from "react";

import { cn } from "@/lib/utils";

export function PageHeader({
  title,
  subtitle,
  actions,
  eyebrow,
  titleId,
  className,
}: {
  /** The h1's content (text, or a sentence with controls, as on the map). */
  title: ReactNode;
  subtitle?: ReactNode;
  actions?: ReactNode;
  eyebrow?: ReactNode;
  titleId?: string;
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
      {actions !== undefined && <div className="flex flex-wrap items-center gap-2">{actions}</div>}
    </header>
  );
}
