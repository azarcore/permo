// Chooses what the map asks the server: a work type from the site's
// catalog, and "now" (follows the clock) or a picked time.

import type { WorkTypeView } from "../api/queries";
import { NOW, toRfc3339 } from "../api/queries";
import { copy } from "../copy";

const MINUTE = 60_000;

/** `<input type="datetime-local">` value (local time, minutes) for an instant. */
function toLocalInput(t: number): string {
  const d = new Date(t);
  const p = (n: number) => String(n).padStart(2, "0");
  return `${d.getFullYear()}-${p(d.getMonth() + 1)}-${p(d.getDate())}T${p(d.getHours())}:${p(d.getMinutes())}`;
}

export function WorkTimeBar({
  workTypes,
  workType,
  onWorkType,
  time,
  onTime,
  end,
  onEnd,
}: {
  workTypes: readonly WorkTypeView[];
  workType: string;
  onWorkType(id: string): void;
  /** NOW or an RFC 3339 time. */
  time: string;
  onTime(time: string): void;
  /** An RFC 3339 end the user picked; undefined: open-ended. */
  end: string | undefined;
  onEnd(end: string | undefined): void;
}) {
  const picked = time !== NOW;
  const pickedAt = picked ? Date.parse(time) : NaN;
  const endAt = end === undefined ? NaN : Date.parse(end);
  return (
    <form className="work-time" onSubmit={(e) => e.preventDefault()}>
      <label className="field work-time__field">
        <span>{copy.map.workType}</span>
        <select value={workType} onChange={(e) => onWorkType(e.target.value)}>
          {workTypes.map((w) => (
            <option key={w.id} value={w.id}>
              {w.name}
            </option>
          ))}
        </select>
      </label>
      <fieldset className="work-time__time">
        <legend>{copy.map.time}</legend>
        <label className="radio">
          <input type="radio" name="time" checked={!picked} onChange={() => onTime(NOW)} />
          {copy.map.now}
        </label>
        <label className="radio">
          <input
            type="radio"
            name="time"
            checked={picked}
            onChange={() => onTime(toRfc3339(Math.floor(Date.now() / MINUTE) * MINUTE))}
          />
          {copy.map.pickTime}
        </label>
        {picked && (
          <label className="field work-time__field">
            <span>{copy.map.at}</span>
            <input
              type="datetime-local"
              value={Number.isNaN(pickedAt) ? "" : toLocalInput(pickedAt)}
              onChange={(e) => {
                const at = new Date(e.target.value).getTime();
                if (!Number.isNaN(at)) onTime(toRfc3339(at));
              }}
            />
          </label>
        )}
        <div className="work-time__until">
          <label className="field work-time__field">
            <span>{copy.map.until}</span>
            <input
              type="datetime-local"
              aria-describedby="work-time-until-hint"
              value={Number.isNaN(endAt) ? "" : toLocalInput(endAt)}
              onChange={(e) => {
                const at = new Date(e.target.value).getTime();
                onEnd(e.target.value === "" || Number.isNaN(at) ? undefined : toRfc3339(at));
              }}
            />
          </label>
          <p id="work-time-until-hint" className="muted small work-time__hint">
            {copy.map.untilHint}
          </p>
        </div>
      </fieldset>
    </form>
  );
}
