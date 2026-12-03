// "Report lost isolation": anyone with a role at the site, in two steps —
// the button, then what was found and on to the signature. The server never
// refuses it for a known certificate; its recorded outcome is shown.

import { useId, useState, type FormEvent } from "react";

import { Button } from "@/components/ui/button";
import { Label } from "@/components/ui/label";
import { Textarea } from "@/components/ui/textarea";
import { cn } from "@/lib/utils";

import { api, apiPath } from "../api/client";
import type { Recorded } from "../api/events";
import { copy } from "../copy";
import { Outcome } from "../outcome/Outcome";
import { useIsolationSign } from "./model";

export function ReportLost({
  site,
  certificate,
  className,
}: {
  site: string;
  certificate: string;
  className?: string;
}) {
  const id = useId();
  const { sign, dialog, last } = useIsolationSign(site);
  const [open, setOpen] = useState(false);
  const [reason, setReason] = useState("");
  const [error, setError] = useState<string | null>(null);

  function stop() {
    setOpen(false);
    setReason("");
    setError(null);
  }

  function submit(e: FormEvent<HTMLFormElement>) {
    e.preventDefault();
    const text = reason.trim();
    if (text === "") {
      setError(copy.reportLost.reasonRequired);
      return;
    }
    stop();
    void sign("report_isolation_lost", (sig) =>
      api.post<Recorded>(apiPath`/api/sites/${site}/certificates/${certificate}/lost`, { reason: text, ...sig }),
    );
  }

  const fieldId = `${id}-reason`;
  const hintId = `${id}-hint`;
  const errorId = `${id}-error`;
  return (
    <div className={cn("grid gap-3", className)}>
      {!open && (
        <Button
          type="button"
          variant="outline"
          className="h-11 w-full font-bold md:h-10"
          aria-label={copy.reportLost.button(certificate)}
          onClick={() => setOpen(true)}
        >
          {copy.reportLost.buttonShort}
        </Button>
      )}
      {open && (
        <form className="grid gap-3 rounded-2xl bg-tile p-4" onSubmit={submit} noValidate>
          <div className="grid gap-2">
            <Label htmlFor={fieldId}>{copy.reportLost.reason}</Label>
            <Textarea
              id={fieldId}
              value={reason}
              rows={3}
              autoFocus
              className="bg-background"
              aria-invalid={error !== null || undefined}
              aria-describedby={error !== null ? `${hintId} ${errorId}` : hintId}
              onChange={(e) => setReason(e.target.value)}
            />
            <p id={hintId} className="text-xs text-muted-foreground">
              {copy.reportLost.reasonHint}
            </p>
          </div>
          {error !== null && (
            // An input problem: weight and a bar, not a safety colour.
            <p id={errorId} className="border-l-4 border-foreground pl-2 text-sm font-semibold" role="alert">
              {error}
            </p>
          )}
          <div className="flex flex-wrap gap-2">
            <Button type="submit" className="font-bold">
              {copy.reportLost.continueToSign}
            </Button>
            <Button type="button" variant="ghost" onClick={stop}>
              {copy.reportLost.cancel}
            </Button>
          </div>
        </form>
      )}
      {last !== null && (
        <div aria-live="polite">
          <h4 className="sr-only">{copy.reportLost.lastOutcome}</h4>
          <Outcome event={last} />
        </div>
      )}
      {dialog}
    </div>
  );
}
