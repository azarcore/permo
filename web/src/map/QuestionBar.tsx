// The map's question, as one sentence: "Can I do [work type] [right now]?".
// Each blank is a button that opens a small popover: the work type opens a
// list; the time offers "Right now" or "At a time", and an optional end.
// The end is only sent when the user sets one (absent: open-ended).

import { useEffect, useId, useRef, useState, type KeyboardEvent } from "react";

import type { WorkTypeView } from "../api/queries";
import { NOW, toRfc3339 } from "../api/queries";
import { copy } from "../copy";
import { fromLocalInput, toLocalInput, whenShort } from "../permits/format";

const MINUTE = 60_000;

type Open = "work" | "time" | null;

export function QuestionBar({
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
  const id = useId();
  const [open, setOpen] = useState<Open>(null);
  // "Set an end" is checked: the field is shown (it sends nothing while empty).
  const [endShown, setEndShown] = useState(end !== undefined);
  const rootRef = useRef<HTMLDivElement>(null);
  const triggers = useRef<Record<string, HTMLButtonElement | null>>({});

  useEffect(() => {
    if (open === null) return;
    const away = (e: MouseEvent) => {
      if (rootRef.current !== null && !rootRef.current.contains(e.target as Node)) setOpen(null);
    };
    document.addEventListener("mousedown", away);
    return () => document.removeEventListener("mousedown", away);
  }, [open]);

  const close = (focus: boolean) => {
    const was = open;
    setOpen(null);
    if (focus && was !== null) triggers.current[was]?.focus();
  };
  const onKeyDown = (e: KeyboardEvent<HTMLElement>) => {
    if (e.key === "Escape" && open !== null) {
      e.preventDefault();
      close(true);
    }
  };

  const picked = time !== NOW;
  const pickedAt = picked ? Date.parse(time) : NaN;
  const endAt = end === undefined ? NaN : Date.parse(end);
  const workName = workTypes.find((w) => w.id === workType)?.name ?? workType;
  const timeText =
    (picked ? copy.map.atShort(whenShort(time)) : copy.map.nowShort) +
    (end === undefined ? "" : `, ${copy.map.untilShort(whenShort(end))}`);

  const toggle = (which: Exclude<Open, null>) => setOpen(open === which ? null : which);

  return (
    <div className="ask" ref={rootRef} onKeyDown={onKeyDown}>
      <h1 className="ask__sentence" id="map-title">
        {copy.map.questionLead}{" "}
        <button
          type="button"
          className="ask__pick"
          aria-haspopup="true"
          aria-expanded={open === "work"}
          aria-controls={`${id}-work`}
          ref={(el) => {
            triggers.current.work = el;
          }}
          onClick={() => toggle("work")}
        >
          {workName}
        </button>{" "}
        <button
          type="button"
          className="ask__pick"
          aria-haspopup="true"
          aria-expanded={open === "time"}
          aria-controls={`${id}-time`}
          ref={(el) => {
            triggers.current.time = el;
          }}
          onClick={() => toggle("time")}
        >
          {timeText}
        </button>
        ?
      </h1>

      {open === "work" && (
        <div id={`${id}-work`} className="ask__popover" role="group" aria-label={copy.map.workType}>
          <ul className="ask__options">
            {workTypes.map((w) => (
              <li key={w.id}>
                <button
                  type="button"
                  className="ask__option"
                  aria-pressed={w.id === workType}
                  onClick={() => {
                    onWorkType(w.id);
                    close(true);
                  }}
                >
                  {w.name}
                </button>
              </li>
            ))}
          </ul>
        </div>
      )}

      {open === "time" && (
        <div id={`${id}-time`} className="ask__popover" role="group" aria-label={copy.map.time}>
          <label className="radio">
            <input type="radio" name={`${id}-when`} checked={!picked} onChange={() => onTime(NOW)} />
            {copy.map.now}
          </label>
          <label className="radio">
            <input
              type="radio"
              name={`${id}-when`}
              checked={picked}
              onChange={() => onTime(toRfc3339(Math.floor(Date.now() / MINUTE) * MINUTE))}
            />
            {copy.map.pickTime}
          </label>
          {picked && (
            <label className="field">
              <span>{copy.map.at}</span>
              <input
                type="datetime-local"
                value={Number.isNaN(pickedAt) ? "" : toLocalInput(pickedAt)}
                onChange={(e) => {
                  const at = fromLocalInput(e.target.value);
                  if (!Number.isNaN(at)) onTime(toRfc3339(at));
                }}
              />
            </label>
          )}
          <label className="check">
            <input
              type="checkbox"
              checked={endShown}
              onChange={(e) => {
                setEndShown(e.target.checked);
                if (!e.target.checked) onEnd(undefined);
              }}
            />
            {copy.map.setEnd}
          </label>
          {endShown && (
            <>
              <label className="field">
                <span>{copy.map.until}</span>
                <input
                  type="datetime-local"
                  aria-describedby={`${id}-until-hint`}
                  value={Number.isNaN(endAt) ? "" : toLocalInput(endAt)}
                  onChange={(e) => {
                    const at = fromLocalInput(e.target.value);
                    onEnd(Number.isNaN(at) ? undefined : toRfc3339(at));
                  }}
                />
              </label>
              <p id={`${id}-until-hint`} className="muted small">
                {copy.map.untilHint}
              </p>
            </>
          )}
        </div>
      )}
    </div>
  );
}
