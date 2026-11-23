// Closing and reopening areas (unsigned): the areas closed and not yet
// reopened (an ended window still listed), each with a reopen button, and a
// form to close one (id, label, volume — a space or a numeric box — and a
// window whose end is optional). Reopening asks for a
// confirmation first: a misclick must not lift a safety closure. Shown to
// site admins
// and area authorities only (from the caller's roles at the site); that is
// a convenience — the server decides and its recorded outcome, a refusal
// included, is always shown.

import { useQueryClient } from "@tanstack/react-query";
import { useEffect, useId, useRef, useState, type FormEvent, type KeyboardEvent } from "react";

import { api, apiPath, userMessage } from "../api/client";
import type { EventBody, Recorded, Shape } from "../api/events";
import { keys } from "../api/keys";
import { toRfc3339, useAreas, useModel, type AreaView } from "../api/queries";
import { isSafetyManager, useSite } from "../api/sites";
import { copy } from "../copy";
import { Outcome } from "../outcome/Outcome";
import { fromLocalInput, toLocalInput, when } from "../permits/format";
import { describeVolume, VolumePicker } from "../permits/VolumePicker";

const MINUTE = 60_000;

function windowText(w: AreaView["window"]): string {
  const end = w.end === undefined || w.end === null ? copy.permits.openEnded : when(w.end);
  return copy.areas.window(copy.permits.windowRange(when(w.start), end));
}

export function AreaControls({ site }: { site: string }) {
  const siteQuery = useSite(site);
  if (!isSafetyManager(siteQuery.data?.roles_of_caller)) return null;
  return <AreaPanel site={site} />;
}

function AreaPanel({ site }: { site: string }) {
  const id = useId();
  const queryClient = useQueryClient();
  const areas = useAreas(site);
  const model = useModel(site);
  const spaces = model.data?.spaces ?? [];

  const [area, setArea] = useState("");
  const [label, setLabel] = useState("");
  const [volume, setVolume] = useState<Shape | null>(null);
  // null: "now" — the time the closure is sent, not a time fixed earlier.
  const [start, setStart] = useState<string | null>(null);
  const [end, setEnd] = useState("");
  // Remounts the volume picker to clear it after a close.
  const [formKey, setFormKey] = useState(0);
  const [confirming, setConfirming] = useState<string | null>(null);
  const reopenButtons = useRef(new Map<string, HTMLButtonElement>());
  // After "Keep closed", focus goes back to that area's Reopen button once it is shown again.
  const [refocus, setRefocus] = useState<string | null>(null);
  useEffect(() => {
    if (refocus === null) return;
    reopenButtons.current.get(refocus)?.focus();
    setRefocus(null);
  }, [refocus]);
  const [errors, setErrors] = useState<string[]>([]);
  const [busy, setBusy] = useState(false);
  const [failure, setFailure] = useState<string | null>(null);
  const [last, setLast] = useState<EventBody | null>(null);

  function refresh() {
    // An area event re-checks permits and changes the map.
    void queryClient.invalidateQueries({ queryKey: keys.areas(site) });
    void queryClient.invalidateQueries({ queryKey: keys.verdictMap(site) });
    void queryClient.invalidateQueries({ queryKey: keys.permits(site) });
  }

  async function record(send: () => Promise<Recorded>) {
    setBusy(true);
    setFailure(null);
    setLast(null);
    try {
      const recorded = await send();
      setLast(recorded.event);
      return recorded.event;
    } catch (err) {
      setFailure(userMessage(err));
      return null;
    } finally {
      setBusy(false);
      refresh();
    }
  }

  function check(): string[] {
    const out: string[] = [];
    if (area.trim() === "") out.push(copy.areas.missingId);
    if (label.trim() === "") out.push(copy.areas.missingLabel);
    if (volume === null) out.push(copy.areas.missingVolume);
    const startAt = start === null ? Date.now() : fromLocalInput(start);
    if (Number.isNaN(startAt)) out.push(copy.areas.missingStart);
    else if (end !== "" && !(fromLocalInput(end) > startAt)) out.push(copy.areas.endBeforeStart);
    return out;
  }

  async function close(e: FormEvent<HTMLFormElement>) {
    e.preventDefault();
    if (busy) return;
    const problems = check();
    setErrors(problems);
    if (problems.length > 0 || volume === null) return;
    const window: { start: string; end?: string } = {
      start: toRfc3339(start === null ? Date.now() : fromLocalInput(start)),
    };
    // No end: closed until reopened.
    if (end !== "") window.end = toRfc3339(fromLocalInput(end));
    const event = await record(() =>
      api.post<Recorded>(apiPath`/api/sites/${site}/areas`, {
        area: area.trim(),
        label: label.trim(),
        volume,
        window,
      }),
    );
    if (event !== null && "outcome" in event && event.outcome.result !== "error") {
      setArea("");
      setLabel("");
      setVolume(null);
      setStart(null);
      setEnd("");
      setFormKey((k) => k + 1);
    }
  }

  function keepClosed(area: string) {
    setConfirming(null);
    setRefocus(area);
  }

  function reopen(a: AreaView) {
    if (busy) return;
    setConfirming(null);
    void record(() => api.del<Recorded>(apiPath`/api/sites/${site}/areas/${a.area}`));
  }

  function onConfirmKey(e: KeyboardEvent<HTMLDivElement>, area: string) {
    if (e.key === "Escape") {
      e.preventDefault();
      keepClosed(area);
    }
  }

  const titleId = `${id}-title`;
  const formTitleId = `${id}-form`;
  const list = areas.data ?? [];

  return (
    <section className="areas" aria-labelledby={titleId}>
      <h1 id={titleId}>{copy.areas.title}</h1>
      <p className="muted small">{copy.areas.intro}</p>

      {areas.isPending && <p className="muted">{copy.areas.loading}</p>}
      {areas.isError && (
        <div className="notice notice--error" role="alert">
          <span className="notice__icon" aria-hidden="true">
            !
          </span>
          <div>
            <p>{userMessage(areas.error)}</p>
            <button type="button" className="button" onClick={() => void areas.refetch()}>
              {copy.errors.retry}
            </button>
          </div>
        </div>
      )}
      {areas.isSuccess && list.length === 0 && <p className="muted">{copy.areas.none}</p>}
      {list.length > 0 && (
        <>
          <ul className="areas__list" aria-labelledby={titleId}>
            {list.map((a) => (
              <li key={a.area} className="areas__item">
                <div>
                  <p className="areas__label">
                    {a.label} <span className="muted small mono">{a.area}</span>
                  </p>
                  <p className="small">{describeVolume(a.volume, spaces)}</p>
                  <p className="muted small">{windowText(a.window)}</p>
                </div>
                {confirming === a.area ? (
                  <div
                    className="areas__confirm"
                    role="group"
                    aria-labelledby={`${id}-confirm-${a.area}`}
                    onKeyDown={(e) => onConfirmKey(e, a.area)}
                  >
                    <p id={`${id}-confirm-${a.area}`} className="areas__confirm-text">
                      {copy.areas.reopenConfirm(a.label)}
                    </p>
                    <div className="permit-actions__buttons">
                      <button type="button" className="button" autoFocus onClick={() => keepClosed(a.area)}>
                        {copy.areas.keepClosed}
                      </button>
                      <button type="button" className="button" disabled={busy} onClick={() => reopen(a)}>
                        {copy.areas.reopenShort}
                      </button>
                    </div>
                  </div>
                ) : (
                  <button
                    type="button"
                    className="button"
                    disabled={busy}
                    aria-label={copy.areas.reopen(a.label)}
                    ref={(el) => {
                      if (el === null) reopenButtons.current.delete(a.area);
                      else reopenButtons.current.set(a.area, el);
                    }}
                    onClick={() => setConfirming(a.area)}
                  >
                    {copy.areas.reopenShort}
                  </button>
                )}
              </li>
            ))}
          </ul>
        </>
      )}

      <form className="form areas__form" aria-labelledby={formTitleId} onSubmit={(e) => void close(e)} noValidate>
        <h3 id={formTitleId}>{copy.areas.closeTitle}</h3>
        <label className="field">
          <span>{copy.areas.areaId}</span>
          <input
            value={area}
            autoComplete="off"
            aria-describedby={`${id}-id-hint`}
            onChange={(e) => setArea(e.target.value)}
          />
        </label>
        <p id={`${id}-id-hint`} className="muted small field__hint">
          {copy.areas.areaIdHint}
        </p>
        <label className="field">
          <span>{copy.areas.label}</span>
          <input
            value={label}
            autoComplete="off"
            aria-describedby={`${id}-label-hint`}
            onChange={(e) => setLabel(e.target.value)}
          />
        </label>
        <p id={`${id}-label-hint`} className="muted small field__hint">
          {copy.areas.labelHint}
        </p>

        <VolumePicker key={formKey} site={site} onChange={setVolume} />

        <div className="create-permit__window">
          <label className="field">
            <span>{copy.areas.start}</span>
            <input
              type="datetime-local"
              value={start ?? toLocalInput(Math.floor(Date.now() / MINUTE) * MINUTE)}
              aria-describedby={`${id}-start-hint`}
              onChange={(e) => setStart(e.target.value)}
            />
          </label>
          <label className="field">
            <span>{copy.areas.end}</span>
            <input
              type="datetime-local"
              value={end}
              min={start ?? undefined}
              aria-describedby={`${id}-end-hint`}
              onChange={(e) => setEnd(e.target.value)}
            />
          </label>
        </div>
        <p id={`${id}-start-hint`} className="muted small field__hint">
          {copy.areas.startHint}
        </p>
        <p id={`${id}-end-hint`} className="muted small field__hint">
          {copy.areas.endHint}
        </p>

        {errors.length > 0 && (
          <div className="notice notice--error" role="alert">
            <span className="notice__icon" aria-hidden="true">
              !
            </span>
            <ul className="create-permit__errors">
              {errors.map((m) => (
                <li key={m}>{m}</li>
              ))}
            </ul>
          </div>
        )}

        <div>
          <button type="submit" className="button button--primary" disabled={busy}>
            {busy ? copy.areas.submitting : copy.areas.submit}
          </button>
        </div>
      </form>

      {failure !== null && (
        <div className="notice notice--error" role="alert">
          <span className="notice__icon" aria-hidden="true">
            !
          </span>
          <p>{failure}</p>
        </div>
      )}
      {last !== null && (
        <div className="areas__last" aria-live="polite">
          <h3 className="visually-hidden">{copy.areas.lastOutcome}</h3>
          <Outcome event={last} />
        </div>
      )}
    </section>
  );
}
