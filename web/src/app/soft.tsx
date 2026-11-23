// The "Soft product" look shared by every screen (spec §2b): soft cards
// (radius 18, hairline outline, no shadow), tiles, id pills and the dark
// row button. Display only; no safety colour lives here.

import { cn } from "@/lib/utils";

/** A soft card's outline: radius 18, a hairline, no shadow (on a Card or any box). */
export const SOFT_CARD = "rounded-2xl border border-hairline bg-card shadow-none";

/** A tile inside a card or the canvas: radius 18, the soft tile grey. */
export const TILE = "rounded-2xl bg-tile";

/** A card or list heading: weight 800, tight tracking. */
export const CARD_TITLE = "text-[0.9375rem] leading-tight font-extrabold tracking-[-0.02em]";

/** The dark "secondary strong" row button (the Overview's "Review"). */
export const DARK_BUTTON =
  "inline-flex h-11 shrink-0 items-center gap-1.5 rounded-xl bg-foreground px-3.5 md:h-9 text-xs font-bold text-background no-underline outline-none hover:bg-foreground/85 focus-visible:ring-[3px] focus-visible:ring-ring focus-visible:ring-inset";

/** The id pill's look: monospace in a blue-tinted pill (also on a Badge asChild link). */
export const ID_PILL = "rounded-[10px] border-transparent bg-pill px-2.5 py-1 font-mono font-bold text-primary";

/** A permit or area id: monospace in a blue-tinted pill. */
export function IdPill({ id, className }: { id: string; className?: string }) {
  return (
    <span className={cn("inline-block shrink-0 text-xs", ID_PILL, className)}>
      {id}
    </span>
  );
}
