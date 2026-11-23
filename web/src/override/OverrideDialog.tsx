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

import { useQueryClient } from "@tanstack/react-query";
import { useId, useRef, useState, type FormEvent } from "react";
import { useParams } from "react-router";

import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogClose,
  DialogContent,
  DialogDescription,
  DialogTitle,
  DialogTrigger,
} from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { NativeSelect } from "@/components/ui/native-select";
import { Textarea } from "@/components/ui/textarea";
import { cn } from "@/lib/utils";

import { api, apiPath } from "../api/client";
import type { EventBody, Recorded } from "../api/events";
import { keys } from "../api/keys";
import { useCatalog, usePermit, type PermitView } from "../api/queries";
import { copy } from "../copy";
import type { ExplainContext } from "../outcome/explain";
import { Outcome } from "../outcome/Outcome";
import { Notice } from "../app/ErrorNotice";
import { useSignedAction } from "../sign/useSignedAction";
import { DIALOG_ACTIONS, DIALOG_CONTENT } from "../sign/dialogStyles";

/**
 * The emergency look: red with the "!" and the word "emergency" (never
 * colour alone), the one non-verdict use of a safety colour.
 */
const EMERGENCY_BUTTON = "border-2 border-emergency bg-emergency font-bold tracking-wide text-white hover:bg-emergency/90";

/** An input problem under its field: weight and a bar, not a safety colour. */
const FIELD_ERROR = "border-l-4 border-foreground pl-2 text-sm font-semibold";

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
      <p id={err(name)} className={FIELD_ERROR}>
        {problems[name]}
      </p>
    );
  const used = chars(fields.reason.trim());
  const field = (name: string) => `${id}-${name}`;

  return (
    <div className="grid gap-2">
      <Dialog
        open={open}
        onOpenChange={(next) => {
          setOpen(next);
          if (!next) setProblems({});
        }}
      >
        {permit.can_override && (
          <DialogTrigger asChild>
            <Button type="button" size="lg" className={cn(EMERGENCY_BUTTON, "w-full")}>
              <span
                aria-hidden="true"
                className="grid size-5 place-items-center rounded-full border-2 border-current text-xs font-extrabold"
              >
                !
              </span>
              {copy.override.button}
            </Button>
          </DialogTrigger>
        )}
        {permit.can_override && stale && <Notice className="text-xs">{copy.override.outOfDate}</Notice>}
        <DialogContent
          showCloseButton={false}
          className={cn(DIALOG_CONTENT, "border-2 border-t-[10px] border-emergency")}
          onPointerDownOutside={(e) => e.preventDefault()}
          onInteractOutside={(e) => e.preventDefault()}
        >
          <div className="grid gap-2">
            <DialogTitle className="flex items-center gap-2 text-lg tracking-wide text-emergency uppercase">
              <span
                aria-hidden="true"
                className="grid size-7 shrink-0 place-items-center rounded-full bg-emergency text-sm font-extrabold text-white"
              >
                !
              </span>
              {copy.override.title}
            </DialogTitle>
            <DialogDescription className="font-semibold text-foreground">{copy.override.intro}</DialogDescription>
          </div>

          {catalog.isSuccess && rules === null ? (
            <>
              <Notice>{copy.override.noRules}</Notice>
              <div className={DIALOG_ACTIONS}>
                <DialogClose asChild>
                  <Button type="button" variant="outline">
                    {copy.override.cancel}
                  </Button>
                </DialogClose>
              </div>
            </>
          ) : (
            <form className="grid gap-4" onSubmit={(e) => void submit(e)} noValidate>
              <div className="grid gap-2">
                <Label htmlFor={field("reason")}>{copy.override.reason}</Label>
                <Textarea
                  id={field("reason")}
                  ref={reasonRef}
                  value={fields.reason}
                  rows={3}
                  autoComplete="off"
                  aria-invalid={problems.reason !== undefined || undefined}
                  aria-describedby={describedBy("reason", true)}
                  onChange={(e) => set({ reason: e.target.value })}
                />
                <p id={hint("reason")} className="text-xs text-muted-foreground">
                  {copy.override.reasonHint(MAX_REASON_CHARS)} {copy.override.reasonCount(used, MAX_REASON_CHARS)}
                </p>
                {fieldError("reason")}
              </div>

              <div className="grid gap-2">
                <Label htmlFor={field("category")}>{copy.override.category}</Label>
                <NativeSelect
                  id={field("category")}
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
                </NativeSelect>
                {fieldError("category")}
              </div>

              <div className="grid gap-2">
                <Label htmlFor={field("duration")}>{copy.override.duration}</Label>
                <Input
                  id={field("duration")}
                  ref={durationRef}
                  type="number"
                  inputMode="numeric"
                  min={1}
                  max={rules?.max_minutes}
                  step={1}
                  className="max-w-40"
                  value={fields.duration}
                  aria-invalid={problems.duration !== undefined || undefined}
                  aria-describedby={describedBy("duration", rules !== null)}
                  onChange={(e) => set({ duration: e.target.value })}
                />
                {rules !== null && (
                  <p id={hint("duration")} className="text-xs text-muted-foreground">
                    {copy.override.durationHint(rules.max_minutes)}
                  </p>
                )}
                {fieldError("duration")}
              </div>

              {problemCount > 0 && (
                <Notice tone="problem" role="alert">
                  {copy.override.fixErrors}
                </Notice>
              )}
              <div className={DIALOG_ACTIONS}>
                <Button type="submit" className={EMERGENCY_BUTTON} disabled={rules === null}>
                  {copy.override.continueToSign}
                </Button>
                <DialogClose asChild>
                  <Button type="button" variant="ghost">
                    {copy.override.cancel}
                  </Button>
                </DialogClose>
              </div>
            </form>
          )}
        </DialogContent>
      </Dialog>

      {last !== null && (
        <div className="override-action__last" aria-live="polite">
          <h3 className="sr-only">{copy.override.lastOutcome}</h3>
          <Outcome event={last.event} context={last.context} />
        </div>
      )}
      {dialog}
    </div>
  );
}
