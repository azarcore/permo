// Moves recorded sample data to the viewer's present: every time is shifted
// by the same amount (now − capture time), so expiries, "clear until" and
// training lapses keep their order relative to each other and to now.

const DAY_MS = 86_400_000;

/** A whole RFC 3339 date-time (the server's `date-time` format). */
const RFC3339 = /^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}(\.\d+)?(Z|[+-]\d{2}:\d{2})$/i;
/** A calendar date (the server's `date` format). */
const DATE = /^\d{4}-\d{2}-\d{2}$/;
/** Date fields are named `*_on` (training `passed_on`, `expires_on`). */
const DATE_FIELD = /_on$/;

function shiftTime(s: string, deltaMs: number, hasFraction: boolean): string {
  const ms = Date.parse(s);
  if (Number.isNaN(ms)) return s;
  const iso = new Date(ms + deltaMs).toISOString();
  // Keep the recorded precision when it had no fraction of a second.
  return hasFraction ? iso : iso.replace(/\.\d{3}Z$/, "Z");
}

function shiftDate(s: string, days: number): string {
  const ms = Date.parse(`${s}T00:00:00Z`);
  if (Number.isNaN(ms)) return s;
  return new Date(ms + days * DAY_MS).toISOString().slice(0, 10);
}

function walk(value: unknown, deltaMs: number, days: number, key: string | null): unknown {
  if (typeof value === "string") {
    const m = RFC3339.exec(value);
    if (m !== null) return shiftTime(value, deltaMs, m[1] !== undefined);
    if (key !== null && DATE_FIELD.test(key) && DATE.test(value)) return shiftDate(value, days);
    return value;
  }
  if (Array.isArray(value)) return value.map((v) => walk(v, deltaMs, days, null));
  if (typeof value === "object" && value !== null) {
    const out: Record<string, unknown> = {};
    for (const [k, v] of Object.entries(value)) out[k] = walk(v, deltaMs, days, k);
    return out;
  }
  return value;
}

/**
 * A copy of `value` with every RFC 3339 timestamp string shifted by
 * `deltaMs`, and every `YYYY-MM-DD` date field (`*_on`) by the whole days
 * in it (rounded down, so a date never lands ahead of its timestamps). Other strings, and the input, are untouched.
 */
export function shiftTimes(value: unknown, deltaMs: number): unknown {
  return walk(value, deltaMs, Math.floor(deltaMs / DAY_MS), null);
}
