// "Withdraw training": a competency assessor (or site admin) withdraws a
// record (for example after an incident), with the reason, then signs. The
// record is chosen with its "Withdraw training" button in the list; this
// panel asks why. Nobody is offered their own records (the server refuses).
//
// Mounted in one fixed place for as long as the screen is: the withdrawal
// refreshes the people view (the record's button goes), and that refetch
// must not unmount the open signing dialog or its outcome.

import { useEffect, useId, useRef, useState, type FormEvent } from "react";

import { Button } from "@/components/ui/button";
import { Card } from "@/components/ui/card";
import { Label } from "@/components/ui/label";
import { Textarea } from "@/components/ui/textarea";
import { cn } from "@/lib/utils";

import { api, apiPath } from "../api/client";
import type { Recorded } from "../api/events";
import { SOFT_CARD } from "../app/soft";
import { copy } from "../copy";
import { Outcome } from "../outcome/Outcome";
import { SECTION_TITLE } from "../permits/section";
import { useTrainingSign } from "./model";

/** The record being withdrawn, as shown when it was chosen. */
export interface WithdrawTarget {
  record: string;
  course: string;
  person: string;
}

/** At most this many characters (the server's limit). */
const REASON_MAX = 1000;

export function WithdrawTraining({
  site,
  target,
  onClose,
}: {
  site: string;
  /** The record chosen; null: nothing being withdrawn (the last outcome stays). */
  target: WithdrawTarget | null;
  /** The withdrawal was recorded or cancelled: the choice is cleared. */
  onClose: () => void;
}) {
  const id = useId();
  const p = copy.people;
  const { sign, dialog, last } = useTrainingSign(site);
  const [reason, setReason] = useState("");
  const [error, setError] = useState<string | null>(null);
  const reasonRef = useRef<HTMLTextAreaElement>(null);

  // A new record chosen: a fresh reason, and the field to type it in.
  const record = target?.record ?? null;
  useEffect(() => {
    setReason("");
    setError(null);
    if (record !== null) reasonRef.current?.focus();
  }, [record]);

  function submit(e: FormEvent<HTMLFormElement>) {
    e.preventDefault();
    if (target === null) return;
    const text = reason.trim();
    if (text === "") {
      setError(p.missingReason);
      reasonRef.current?.focus();
      return;
    }
    if ([...text].length > REASON_MAX) {
      setError(p.reasonTooLong);
      reasonRef.current?.focus();
      return;
    }
    setError(null);
    // The reason stays until the withdrawal is recorded: a cancelled or
    // failed signing keeps it for another try.
    void sign("withdraw_training", (sig) =>
      api.post<Recorded>(apiPath`/api/sites/${site}/training/${target.record}/withdraw`, { reason: text, ...sig }),
    ).then((result) => {
      if (result.kind === "ok") onClose();
    });
  }

  const headingId = `${id}-title`;
  const reasonId = `${id}-reason`;
  const hintId = `${id}-hint`;
  const errorId = `${id}-error`;
  if (target === null && last === null && dialog === null) return null;
  return (
    <Card className={cn(SOFT_CARD, "gap-4 p-5")}>
      <div className="grid gap-1">
        <h2 id={headingId} className={SECTION_TITLE}>
          {p.withdraw}
        </h2>
        {target !== null && (
          <p className="text-sm font-semibold">{p.withdrawFor(target.record, target.course, target.person)}</p>
        )}
        <p className="text-sm text-muted-foreground">{p.withdrawIntro}</p>
      </div>
      {target !== null && (
        <form aria-labelledby={headingId} className="grid gap-4" onSubmit={submit} noValidate>
          <div className="grid gap-2">
            <Label htmlFor={reasonId}>{p.reason}</Label>
            <Textarea
              id={reasonId}
              ref={reasonRef}
              value={reason}
              rows={3}
              className="bg-background"
              aria-invalid={error !== null || undefined}
              aria-describedby={[hintId, error !== null ? errorId : null].filter(Boolean).join(" ")}
              onChange={(e) => setReason(e.target.value)}
            />
            <p id={hintId} className="text-xs text-muted-foreground">
              {p.reasonHint}
            </p>
          </div>
          {error !== null && (
            <p id={errorId} className="border-l-4 border-foreground pl-2 text-sm font-semibold" role="alert">
              {error}
            </p>
          )}
          <div className="flex flex-wrap gap-2">
            <Button type="submit" className="font-bold">
              {p.continueToSign}
            </Button>
            <Button type="button" variant="ghost" onClick={onClose}>
              {p.cancel}
            </Button>
          </div>
        </form>
      )}
      {last !== null && (
        <div aria-live="polite">
          <h3 className="sr-only">{p.lastOutcome}</h3>
          <Outcome event={last} />
        </div>
      )}
      {dialog}
    </Card>
  );
}
