// The emergency override of a permit: shown only when the server says the
// caller may override it (`can_override`). The dialog asks for a reason
// (1–500 characters), a category from the site's list and a duration within
// the site's maximum (the catalog's `override` rules), then hands over to
// the signing dialog with the packs' `override` statement. The checks here
// only help fill the form in; the server decides and its recorded outcome is
// shown. After any result the permit and the overrides report are
// re-fetched. The button stays enabled when the permit view is out of date
// (a failed refresh): an emergency path is not blocked by the client's
// staleness — it says so, and the server decides.

import * as Dialog from "@radix-ui/react-dialog";
import { useQueryClient } from "@tanstack/react-query";
import { useId, useRef, useState, type FormEvent } from "react";
import { useParams } from "react-router";

import { api, apiPath } from "../api/client";
import type { EventBody } from "../api/events";
import { keys } from "../api/keys";
import { useCatalog, usePermit, type PermitView } from "../api/queries";
import { copy } from "../copy";
import type { ExplainContext } from "../outcome/explain";
import { Outcome } from "../outcome/Outcome";
import { useSignedAction, type Recorded } from "../sign/useSignedAction";

/** The longest reason the server accepts, in characters. */
export const MAX_REASON_CHARS = 500;

interface Fields {
  reason: string;
  category: string;
  duration: string;
}

interface Problems {
  reason?: string;
  category?: string;
  duration?: string;
}

/** Characters as the server counts them (Unicode scalar values). */
function chars(s: string): number {
  return [...s].length;
}

/** What the form still needs; empty when it can go to signing. */
export function checkOverride(fields: Fields, categories: readonly string[], maxMinutes: number): Problems {
  const out: Problems = {};
  const reason = fields.reason.trim();
  if (reason === "") out.reason = copy.override.reasonRequired;
  else if (chars(reason) > MAX_REASON_CHARS) out.reason = copy.override.reasonTooLong(MAX_REASON_CHARS);
  if (!categories.includes(fields.category)) out.category = copy.override.categoryRequired;
  const minutes = Number(fields.duration.trim());
  if (fields.duration.trim() === "" || !Number.isInteger(minutes) || minutes < 1 || minutes > maxMinutes) {
    out.duration = copy.override.durationInvalid(maxMinutes);
  }
  return out;
}

const EMPTY: Fields = { reason: "", category: "", duration: "" };

export function OverrideAction({ permit }: { permit: PermitView }) {
  const { site = "" } = useParams();
  const queryClient = useQueryClient();
  const catalog = useCatalog(site);
  // The same query as the permit screen (no extra request): its status.
  const permitQuery = usePermit(site, permit.id);
  const stale = permitQuery.status !== "success";
  const { run, dialog } = useSignedAction(site);
  const id = useId();
  const [open, setOpen] = useState(false);
  const [fields, setFields] = useState<Fields>(EMPTY);
  const [problems, setProblems] = useState<Problems>({});
  const [last, setLast] = useState<{ event: EventBody; context: ExplainContext } | null>(null);
  const reasonRef = useRef<HTMLTextAreaElement>(null);
  const categoryRef = useRef<HTMLSelectElement>(null);
  const durationRef = useRef<HTMLInputElement>(null);

  // Only the button follows `can_override`: a live refetch that turns it
  // off must not take away a form, a signing or an outcome on screen.
  if (!permit.can_override && !open && last === null && dialog === null) return null;

  const rules = catalog.data?.override ?? null;
  const set = (patch: Partial<Fields>) => setFields((f) => ({ ...f, ...patch }));

  async function submit(e: FormEvent<HTMLFormElement>) {
    e.preventDefault();
    if (rules === null) return;
    const found = checkOverride(fields, rules.categories, rules.max_minutes);
    setProblems(found);
    if (Object.keys(found).length > 0) {
      // The first field to fix gets focus; its error is in its description.
      const first =
        found.reason !== undefined ? reasonRef : found.category !== undefined ? categoryRef : durationRef;
      first.current?.focus();
      return;
    }

    const body = {
      reason: fields.reason.trim(),
      category: fields.category,
      duration_minutes: Number(fields.duration.trim()),
    };
    const context: ExplainContext = { fromState: permit.state };
    setLast(null);
    // The signing dialog opens over this one; cancelling it comes back here.
    const result = await run(
      "override",
      (sig) => api.post<Recorded>(apiPath`/api/sites/${site}/permits/${permit.id}/override`, { ...body, ...sig }),
      { context },
    );
    if (result.event !== undefined) {
      setLast({ event: result.event, context });
      setOpen(false);
      setFields(EMPTY);
      setProblems({});
    }
    // After any result: a timed-out send may still have been recorded.
    void queryClient.invalidateQueries({ queryKey: keys.permits(site) });
    void queryClient.invalidateQueries({ queryKey: keys.overrides(site) });
  }

  const err = (name: keyof Problems) => `${id}-${name}-error`;
  const hint = (name: string) => `${id}-${name}-hint`;
  /** Only ids of elements on screen: a hint that is not rendered is not named. */
  const describedBy = (name: keyof Problems, hinted: boolean) => {
    const ids = [hinted ? hint(name) : null, problems[name] !== undefined ? err(name) : null].filter(
      (x) => x !== null,
    );
    return ids.length > 0 ? ids.join(" ") : undefined;
  };
  const problemCount = Object.keys(problems).length;
  const fieldError = (name: keyof Problems) =>
    problems[name] === undefined ? null : (
      <p id={err(name)} className="small field__error">
        {problems[name]}
      </p>
    );
  const used = chars(fields.reason.trim());

  return (
    <div className="override-action">
      <Dialog.Root
        open={open}
        onOpenChange={(next) => {
          setOpen(next);
          if (!next) setProblems({});
        }}
      >
        {permit.can_override && (
          <Dialog.Trigger asChild>
            <button type="button" className="button button--emergency">
              <span aria-hidden="true" className="button__icon">
                !
              </span>
              {copy.override.button}
            </button>
          </Dialog.Trigger>
        )}
        {permit.can_override && stale && <p className="notice small">{copy.override.outOfDate}</p>}
        <Dialog.Portal>
          <Dialog.Overlay className="sign-dialog__overlay" />
          <Dialog.Content
            className="sign-dialog override-dialog"
            onPointerDownOutside={(e) => e.preventDefault()}
            onInteractOutside={(e) => e.preventDefault()}
          >
            <Dialog.Title className="sign-dialog__title override-dialog__title">
              <span aria-hidden="true" className="override-dialog__icon">
                !
              </span>
              {copy.override.title}
            </Dialog.Title>
            <Dialog.Description className="override-dialog__intro">{copy.override.intro}</Dialog.Description>

            {catalog.isSuccess && rules === null ? (
              <>
                <p className="notice">{copy.override.noRules}</p>
                <div className="sign-dialog__actions">
                  <Dialog.Close asChild>
                    <button type="button" className="button">
                      {copy.override.cancel}
                    </button>
                  </Dialog.Close>
                </div>
              </>
            ) : (
              <form className="form" onSubmit={(e) => void submit(e)} noValidate>
                <label className="field">
                  <span>{copy.override.reason}</span>
                  <textarea
                    ref={reasonRef}
                    value={fields.reason}
                    rows={3}
                    autoComplete="off"
                    aria-invalid={problems.reason !== undefined || undefined}
                    aria-describedby={describedBy("reason", true)}
                    onChange={(e) => set({ reason: e.target.value })}
                  />
                </label>
                <p id={hint("reason")} className="muted small field__hint">
                  {copy.override.reasonHint(MAX_REASON_CHARS)} {copy.override.reasonCount(used, MAX_REASON_CHARS)}
                </p>
                {fieldError("reason")}

                <label className="field">
                  <span>{copy.override.category}</span>
                  <select
                    ref={categoryRef}
                    value={fields.category}
                    aria-invalid={problems.category !== undefined || undefined}
                    aria-describedby={problems.category !== undefined ? err("category") : undefined}
                    onChange={(e) => set({ category: e.target.value })}
                  >
                    <option value="">{copy.override.chooseCategory}</option>
                    {(rules?.categories ?? []).map((c) => (
                      <option key={c} value={c}>
                        {c}
                      </option>
                    ))}
                  </select>
                </label>
                {fieldError("category")}

                <label className="field">
                  <span>{copy.override.duration}</span>
                  <input
                    ref={durationRef}
                    type="number"
                    inputMode="numeric"
                    min={1}
                    max={rules?.max_minutes}
                    step={1}
                    value={fields.duration}
                    aria-invalid={problems.duration !== undefined || undefined}
                    aria-describedby={describedBy("duration", rules !== null)}
                    onChange={(e) => set({ duration: e.target.value })}
                  />
                </label>
                {rules !== null && (
                  <p id={hint("duration")} className="muted small field__hint">
                    {copy.override.durationHint(rules.max_minutes)}
                  </p>
                )}
                {fieldError("duration")}

                {problemCount > 0 && (
                  <p className="small field__error" role="alert">
                    {copy.override.fixErrors}
                  </p>
                )}
                <div className="sign-dialog__actions">
                  <button type="submit" className="button button--emergency" disabled={rules === null}>
                    {copy.override.continueToSign}
                  </button>
                  <Dialog.Close asChild>
                    <button type="button" className="button button--quiet">
                      {copy.override.cancel}
                    </button>
                  </Dialog.Close>
                </div>
              </form>
            )}
          </Dialog.Content>
        </Dialog.Portal>
      </Dialog.Root>

      {last !== null && (
        <div className="override-action__last" aria-live="polite">
          <h3 className="visually-hidden">{copy.override.lastOutcome}</h3>
          <Outcome event={last.event} context={last.context} />
        </div>
      )}
      {dialog}
    </div>
  );
}
