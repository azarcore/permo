// The permit screen's building blocks: one heading scale (the permit's
// title is the page's h1 when the permit is its own page on a phone, an h2
// under the "Permits" header otherwise) and the Card every section sits in.

import { createContext, useContext, type ReactNode } from "react";

import { Card } from "@/components/ui/card";
import { cn } from "@/lib/utils";

import { SOFT_CARD } from "../app/soft";

type Level = 1 | 2 | 3 | 4 | 5 | 6;
type HeadingTag = "h1" | "h2" | "h3" | "h4" | "h5" | "h6";

/** The level of the permit title. */
const TitleLevel = createContext<Level>(2);

export function PermitTitleLevel({ level, children }: { level: 1 | 2; children: ReactNode }) {
  return <TitleLevel.Provider value={level}>{children}</TitleLevel.Provider>;
}

/** The heading tag `depth` levels under the permit title (0: the title itself). */
export function usePermitHeading(depth = 1): HeadingTag {
  const level = Math.min(6, useContext(TitleLevel) + depth) as Level;
  return `h${level}`;
}

/** Shared look of a section title. */
export const SECTION_TITLE = "text-base leading-tight font-extrabold tracking-[-0.02em]";

/** A permit section: a Card, a region named by its heading. */
export function SectionCard({
  title,
  id,
  className,
  titleClassName,
  children,
}: {
  title: ReactNode;
  id: string;
  className?: string;
  titleClassName?: string;
  children: ReactNode;
}) {
  const H = usePermitHeading();
  return (
    <Card role="region" aria-labelledby={id} className={cn(SOFT_CARD, "gap-3 p-5", className)}>
      <H id={id} className={cn(SECTION_TITLE, titleClassName)}>
        {title}
      </H>
      {children}
    </Card>
  );
}
