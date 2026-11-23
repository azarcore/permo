// Time left on an emergency override, counted down to the server's
// `expires_at` (never a time the UI works out itself). It is shown only
// while the server reports the override in effect; the server ends it on
// its next tick, and the tick re-fetches the permit, which removes it. Past
// `expires_at` it never reads as still running.

import { useEffect, useState } from "react";

import { copy } from "../copy";
import { whenShort } from "../permits/format";

const SECOND = 1000;

/** Time left until `expiresAt` (ms) at `now`, in words; null when none is left. */
export function remaining(expiresAt: number, now: number): string | null {
  const left = expiresAt - now;
  if (!(left > 0)) return null;
  const totalSeconds = Math.floor(left / SECOND);
  const h = Math.floor(totalSeconds / 3600);
  const m = Math.floor((totalSeconds % 3600) / 60);
  const s = totalSeconds % 60;
  return h > 0 ? copy.override.hoursMinutes(h, m) : copy.override.minutesSeconds(m, s);
}

export function Countdown({
  expiresAt,
  current,
}: {
  /** The server's `expires_at` (RFC 3339). */
  expiresAt: string;
  /** Whether the permit view is current (live and re-fetched). */
  current: boolean;
}) {
  const [now, setNow] = useState(() => Date.now());
  const end = Date.parse(expiresAt);
  const left = Number.isNaN(end) ? null : remaining(end, now);
  const running = left !== null;

  useEffect(() => {
    if (!running) return;
    const timer = setInterval(() => setNow(Date.now()), SECOND);
    return () => clearInterval(timer);
  }, [running]);

  // Red here is the emergency override
  // (with the "!" and the words), the one non-verdict use of it.
  return (
    <div className="grid gap-1">
      {running ? (
        // A timer is not announced on every second; the end is (below).
        <p
          className="flex flex-wrap items-baseline gap-x-2 gap-y-0.5 text-lg font-bold text-emergency tabular-nums"
          role="timer"
          aria-atomic="true"
        >
          <span
            aria-hidden="true"
            className="grid size-5 shrink-0 place-items-center self-center rounded-full bg-emergency text-xs font-bold text-white"
          >
            !
          </span>
          {copy.override.endsIn(left)}{" "}
          <span className="text-xs font-normal text-muted-foreground">
            (<time dateTime={expiresAt}>{whenShort(expiresAt)}</time>)
          </span>
        </p>
      ) : null}
      <p className="text-sm font-semibold empty:hidden" aria-live="polite">
        {running ? "" : copy.override.timeUp}
      </p>
      {!current && <p className="text-xs font-semibold">{copy.override.notCurrent}</p>}
    </div>
  );
}
