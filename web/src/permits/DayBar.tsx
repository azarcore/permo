// The days a permit's window covers, midnight to midnight, with the window
// filled in and its start and end as ticks.

const DAY = 86_400_000;
/** Ticks closer than this share of the bar (about two labels wide) share one label. */
const CLOSE_PCT = 22;
/** A combined label starting past this share is right-aligned at the end tick. */
const FLIP_PCT = 70;

function hm(d: Date): string {
  const p = (n: number) => String(n).padStart(2, "0");
  return `${p(d.getHours())}:${p(d.getMinutes())}`;
}

function midnight(d: Date): number {
  return new Date(d.getFullYear(), d.getMonth(), d.getDate()).getTime();
}

export function DayBar({ start, end }: { start: string; end: string }) {
  const s = new Date(start);
  const e = new Date(end);
  if (Number.isNaN(s.getTime()) || Number.isNaN(e.getTime()) || e.getTime() < s.getTime()) return <></>;

  const from = midnight(s);
  // Up to the midnight at or after the end (a window ending at midnight stops there).
  const endDay = midnight(e);
  const to = e.getTime() === endDay ? Math.max(endDay, from + DAY) : endDay + DAY;
  const days = Math.max(1, Math.round((to - from) / (DAY)));
  const total = to - from;
  const left = ((s.getTime() - from) / total) * 100;
  const width = Math.max(((e.getTime() - s.getTime()) / total) * 100, 0.5);
  const right = ((e.getTime() - from) / total) * 100;

  return (
    <div className="daybar" data-days={days}>
      <div className="daybar__track" aria-hidden="true">
        <span className="daybar__span" style={{ left: `${left}%`, width: `${width}%` }} />
        {Array.from({ length: days - 1 }, (_, i) => (
          <span key={i} className="daybar__midnight" style={{ left: `${((i + 1) / days) * 100}%` }} />
        ))}
      </div>
      <div className="daybar__ticks">
        {right - left < CLOSE_PCT ? (
          // Too close for two labels: one label for both, kept inside the bar.
          <span
            className={`daybar__tick${left > FLIP_PCT ? " daybar__tick--end" : ""}`}
            style={{ left: `${left > FLIP_PCT ? right : left}%` }}
          >
            {hm(s)}–{hm(e)}
          </span>
        ) : (
          <>
            <span className="daybar__tick" style={{ left: `${left}%` }}>
              {hm(s)}
            </span>
            <span className="daybar__tick daybar__tick--end" style={{ left: `${right}%` }}>
              {hm(e)}
            </span>
          </>
        )}
      </div>
    </div>
  );
}
