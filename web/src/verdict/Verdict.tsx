// A verdict as colour + icon + label (never colour alone). The UI only
// shows the server's verdict; when what is shown may not be current, every
// verdict is grey "not current", whatever the last known value was.

import type { Verdict as VerdictValue } from "../api/queries";
import { copy } from "../copy";

export type VerdictShown = VerdictValue | "unknown";

const ICONS: Record<VerdictShown, string> = {
  green: "✓",
  conditional: "!",
  red: "✕",
  unknown: "?",
};

/** What to show for a server verdict: "unknown" unless it is current. */
export function shownVerdict(value: VerdictValue | undefined, current: boolean): VerdictShown {
  return current && value !== undefined ? value : "unknown";
}

export function verdictLabel(shown: VerdictShown): string {
  return copy.verdict[shown];
}

export function Verdict({
  value,
  current,
  size = "normal",
}: {
  /** The server's verdict; undefined when there is none (yet). */
  value: VerdictValue | undefined;
  current: boolean;
  size?: "normal" | "large";
}) {
  const shown = shownVerdict(value, current);
  return (
    <span className={`verdict verdict--${shown}${size === "large" ? " verdict--large" : ""}`}>
      <span className="verdict__icon" aria-hidden="true">
        {ICONS[shown]}
      </span>
      <span className="verdict__label">{verdictLabel(shown)}</span>
    </span>
  );
}
