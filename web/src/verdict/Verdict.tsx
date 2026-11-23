// A verdict as colour + icon + label (never colour alone). The UI only
// shows the server's verdict; when what is shown may not be current, every
// verdict is grey "not current", whatever the last known value was.

import { Badge } from "@/components/ui/badge";
import { cn } from "@/lib/utils";

import type { Verdict as VerdictValue } from "../api/queries";
import { copy } from "../copy";

export type VerdictShown = VerdictValue | "unknown";

const ICONS: Record<VerdictShown, string> = {
  green: "✓",
  conditional: "!",
  red: "✕",
  unknown: "?",
};

/** The badge per verdict: the verdict's tint, its colour as the border. */
export const VERDICT_CLASSES: Record<VerdictShown, string> = {
  green: "border-verdict-ok bg-verdict-ok-bg",
  conditional: "border-verdict-ctl bg-verdict-ctl-bg",
  red: "border-verdict-no bg-verdict-no-bg",
  // Not current: grey, dotted, ink text (never white on grey, never green).
  unknown: "border-dotted border-verdict-unk bg-verdict-unk-bg",
};

/** The round icon: white on the verdict colour; ink on grey when not current. */
export const ICON_CLASSES: Record<VerdictShown, string> = {
  green: "bg-verdict-ok text-white",
  conditional: "bg-verdict-ctl text-white",
  red: "bg-verdict-no text-white",
  unknown: "border-[1.5px] border-foreground bg-verdict-unk-bg text-foreground",
};

const KNOWN: ReadonlySet<string> = new Set(["green", "conditional", "red"]);

/**
 * What to show for a server verdict: "unknown" unless it is current and one
 * this UI knows (a value from a newer server is never guessed at).
 */
export function shownVerdict(value: string | undefined, current: boolean): VerdictShown {
  return current && value !== undefined && KNOWN.has(value) ? (value as VerdictValue) : "unknown";
}

export function verdictLabel(shown: VerdictShown): string {
  return copy.verdict[shown];
}

export function Verdict({
  value,
  current,
  size = "normal",
}: {
  /** The server's verdict (as sent); undefined when there is none (yet). */
  value: string | undefined;
  current: boolean;
  size?: "normal" | "large";
}) {
  const shown = shownVerdict(value, current);
  const large = size === "large";
  // verdict / verdict--<shown> / verdict__icon are test hooks.
  return (
    <Badge
      variant="outline"
      className={cn(
        `verdict verdict--${shown}`,
        "gap-1.5 border-[1.5px] py-0.5 pr-2.5 pl-0.5 font-semibold text-foreground",
        large && "py-1 pr-3.5 pl-1 text-base",
        VERDICT_CLASSES[shown],
      )}
    >
      <span
        className={cn(
          "verdict__icon grid size-[1.125rem] shrink-0 place-items-center rounded-full text-[0.6875rem] leading-none font-bold",
          large && "size-7 text-sm",
          ICON_CLASSES[shown],
        )}
        aria-hidden="true"
      >
        {ICONS[shown]}
      </span>
      <span className="verdict__label">{verdictLabel(shown)}</span>
    </Badge>
  );
}
