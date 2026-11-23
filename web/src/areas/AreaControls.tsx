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

import { Button } from "@/components/ui/button";
import { Card } from "@/components/ui/card";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { cn } from "@/lib/utils";

import { api, apiPath, userMessage } from "../api/client";
import type { EventBody, Recorded, Shape } from "../api/events";
import { keys } from "../api/keys";
import { toRfc3339, useAreas, useModel, useSiteName, type AreaView } from "../api/queries";
import { isSafetyManager, useSite } from "../api/sites";
import { ErrorNotice, Notice } from "../app/Notice";
import { PageHeader } from "../app/PageHeader";
import { IdPill, SOFT_CARD } from "../app/soft";
import { copy } from "../copy";
import { Outcome } from "../outcome/Outcome";
import { fromLocalInput, toLocalInput, whenShort } from "../permits/format";
import { SECTION_TITLE } from "../permits/section";
import { describeVolume, VolumePicker } from "../permits/VolumePicker";

const MINUTE = 60_000;

function windowText(w: AreaView["window"]): string {
  return w.end === undefined || w.end === null
    ? copy.areas.windowOpen(whenShort(w.start))
    : copy.areas.window(whenShort(w.start), whenShort(w.end));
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

  const siteName = useSiteName(site);
  const titleId = `${id}-title`;
  const formTitleId = `${id}-form`;
  const list = areas.data ?? [];

  // areas__list, areas__confirm and areas__form stay as hooks (the e2e).
  return (
    <section className="grid gap-6" aria-labelledby={titleId}>
      <PageHeader titleId={titleId} eyebrow={siteName} title={copy.areas.title} subtitle={copy.areas.intro} />

      {areas.isPending && <p className="text-sm text-muted-foreground">{copy.areas.loading}</p>}
      {areas.isError && <ErrorNotice message={userMessage(areas.error)} onRetry={() => void areas.refetch()} />}

      <div className="grid items-start gap-4 md:gap-6 lg:grid-cols-[minmax(0,2fr)_minmax(0,3fr)]">
        <Card className={cn(SOFT_CARD, "gap-0 overflow-hidden py-0")}>
          {areas.isSuccess && list.length === 0 && (
            <p className="px-5 py-8 text-center text-sm text-muted-foreground">{copy.areas.none}</p>
          )}
          {list.length > 0 && (
            <ul className="areas__list divide-y divide-hairline" aria-labelledby={titleId}>
              {list.map((a) => (
                <li key={a.area} className="grid gap-3 px-5 py-4">
                  <div className="grid gap-0.5">
                    <p className="flex flex-wrap items-center gap-2 font-bold">
                      {a.label}{" "}
                      <IdPill id={a.area} />
                    </p>
                    <p className="text-sm">{describeVolume(a.volume, spaces)}</p>
                    <p className="text-xs text-muted-foreground">{windowText(a.window)}</p>
                  </div>
                  {confirming === a.area ? (
                    <div
                      className="areas__confirm grid gap-3 rounded-xl border-l-4 border-l-foreground bg-tile p-3.5"
                      role="group"
                      aria-labelledby={`${id}-confirm-${a.area}`}
                      onKeyDown={(e) => onConfirmKey(e, a.area)}
                    >
                      <p id={`${id}-confirm-${a.area}`} className="text-sm font-semibold">
                        {copy.areas.reopenConfirm(a.label)}
                      </p>
                      <div className="flex flex-wrap gap-2">
                        <Button type="button" autoFocus onClick={() => keepClosed(a.area)}>
                          {copy.areas.keepClosed}
                        </Button>
                        <Button type="button" variant="outline" disabled={busy} onClick={() => reopen(a)}>
                          {copy.areas.reopenShort}
                        </Button>
                      </div>
                    </div>
                  ) : (
                    <Button
                      type="button"
                      size="sm"
                      // The dark "secondary strong" row button.
                      className="w-fit rounded-[10px] bg-foreground px-3.5 font-bold text-background shadow-none hover:bg-foreground/85"
                      disabled={busy}
                      aria-label={copy.areas.reopen(a.label)}
                      ref={(el) => {
                        if (el === null) reopenButtons.current.delete(a.area);
                        else reopenButtons.current.set(a.area, el);
                      }}
                      onClick={() => setConfirming(a.area)}
                    >
                      {copy.areas.reopenShort}
                    </Button>
                  )}
                </li>
              ))}
            </ul>
          )}
        </Card>

        <Card className={cn(SOFT_CARD, "gap-0 p-5 md:p-6")}>
          <form className="areas__form grid gap-5" aria-labelledby={formTitleId} onSubmit={(e) => void close(e)} noValidate>
            <h2 id={formTitleId} className={SECTION_TITLE}>
              {copy.areas.closeTitle}
            </h2>
            <div className="grid gap-4 sm:grid-cols-2">
              <div className="grid content-start gap-2">
                <Label htmlFor={`${id}-id`}>{copy.areas.areaId}</Label>
                <Input
                  id={`${id}-id`}
                  value={area}
                  autoComplete="off"
                  className="font-mono"
                  aria-describedby={`${id}-id-hint`}
                  onChange={(e) => setArea(e.target.value)}
                />
                <p id={`${id}-id-hint`} className="text-xs text-muted-foreground">
                  {copy.areas.areaIdHint}
                </p>
              </div>
              <div className="grid content-start gap-2">
                <Label htmlFor={`${id}-label`}>{copy.areas.label}</Label>
                <Input
                  id={`${id}-label`}
                  value={label}
                  autoComplete="off"
                  aria-describedby={`${id}-label-hint`}
                  onChange={(e) => setLabel(e.target.value)}
                />
                <p id={`${id}-label-hint`} className="text-xs text-muted-foreground">
                  {copy.areas.labelHint}
                </p>
              </div>
            </div>

            <VolumePicker key={formKey} site={site} onChange={setVolume} />

            <div className="grid gap-4 sm:grid-cols-2">
                <div className="grid content-start gap-2">
                  <Label htmlFor={`${id}-start`}>{copy.areas.start}</Label>
                  <Input
                    id={`${id}-start`}
                    type="datetime-local"
                    value={start ?? toLocalInput(Math.floor(Date.now() / MINUTE) * MINUTE)}
                    aria-describedby={`${id}-start-hint`}
                    onChange={(e) => setStart(e.target.value)}
                  />
                  <p id={`${id}-start-hint`} className="text-xs text-muted-foreground">
                    {copy.areas.startHint}
                  </p>
                </div>
                <div className="grid content-start gap-2">
                  <Label htmlFor={`${id}-end`}>{copy.areas.end}</Label>
                  <Input
                    id={`${id}-end`}
                    type="datetime-local"
                    value={end}
                    min={start ?? undefined}
                    aria-describedby={`${id}-end-hint`}
                    onChange={(e) => setEnd(e.target.value)}
                  />
                  <p id={`${id}-end-hint`} className="text-xs text-muted-foreground">
                    {copy.areas.endHint}
                  </p>
                </div>
            </div>

            {errors.length > 0 && (
              // Input problems: weight and a bar, not a safety colour.
              <Notice tone="problem" role="alert">
                <ul className="grid list-disc gap-1 pl-4">
                  {errors.map((m) => (
                    <li key={m}>{m}</li>
                  ))}
                </ul>
              </Notice>
            )}

            <div>
              <Button type="submit" size="lg" className="font-bold" disabled={busy}>
                {busy ? copy.areas.submitting : copy.areas.submit}
              </Button>
            </div>
          </form>
        </Card>
      </div>

      {failure !== null && (
        <Notice tone="problem" role="alert">
          <p>{failure}</p>
        </Notice>
      )}
      {last !== null && (
        <div aria-live="polite">
          <h3 className="sr-only">{copy.areas.lastOutcome}</h3>
          <Outcome event={last} />
        </div>
      )}
    </section>
  );
}
