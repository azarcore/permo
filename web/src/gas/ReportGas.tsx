// "Report gas": anyone with a role at the site. The gases smelled, seen or
// measured and a note, then the signature. On Check here it takes two steps
// (the button, then the form) for the chosen space; on the gas tests screen
// the form is open and asks where. The space reported (and every leaf
// beneath it) is unsafe until a passing test; the recorded outcome is shown.
//
// The parent keeps this mounted in one place: the report itself makes the
// space unsafe, and the live refetch must not unmount the open signing
// dialog or its outcome.

import { useId, useState, type FormEvent } from "react";

import { Button } from "@/components/ui/button";
import { Checkbox } from "@/components/ui/checkbox";
import { Label } from "@/components/ui/label";
import { NativeSelect } from "@/components/ui/native-select";
import { Textarea } from "@/components/ui/textarea";
import { cn } from "@/lib/utils";

import { api, apiPath } from "../api/client";
import type { Recorded } from "../api/events";
import type { GasDefView, SpaceView } from "../api/queries";
import { copy } from "../copy";
import { Outcome } from "../outcome/Outcome";
import { useGasSign } from "./model";

export function ReportGas({
  site,
  gases,
  space,
  spaces = [],
  twoStep = false,
  className,
}: {
  site: string;
  /** The gases of the active gas pack, in pack order. */
  gases: readonly GasDefView[];
  /** The space reported; absent: the form asks (from `spaces`). */
  space?: string;
  spaces?: readonly SpaceView[];
  /** A button first, then the form (Check here). */
  twoStep?: boolean;
  className?: string;
}) {
  const id = useId();
  const { sign, dialog, last, refusal } = useGasSign(site);
  const [open, setOpen] = useState(!twoStep);
  const [where, setWhere] = useState("");
  const [picked, setPicked] = useState<ReadonlySet<string>>(new Set());
  const [note, setNote] = useState("");
  const [error, setError] = useState<string | null>(null);

  function reset() {
    setOpen(!twoStep);
    setWhere("");
    setPicked(new Set());
    setNote("");
    setError(null);
  }

  function toggle(gas: string, on: boolean) {
    setPicked((prev) => {
      const next = new Set(prev);
      if (on) next.add(gas);
      else next.delete(gas);
      return next;
    });
  }

  function submit(e: FormEvent<HTMLFormElement>) {
    e.preventDefault();
    const target = space ?? where;
    if (target === "") {
      setError(copy.gas.missingReportSpace);
      return;
    }
    // In pack order, as listed.
    const chosen = gases.filter((g) => picked.has(g.id)).map((g) => g.id);
    if (chosen.length === 0) {
      setError(copy.gas.missingGasesPicked);
      return;
    }
    setError(null);
    // The form (and what was typed) stays until the report is recorded: a
    // cancelled or failed signing keeps it for another try.
    void sign("report_gas", (sig) =>
      api.post<Recorded>(apiPath`/api/sites/${site}/gas-reports`, {
        space: target,
        gases: chosen,
        note: note.trim(),
        ...sig,
      }),
    ).then((result) => {
      if (result.kind === "ok") reset();
    });
  }

  const spaceId = `${id}-space`;
  const noteId = `${id}-note`;
  const hintId = `${id}-hint`;
  const errorId = `${id}-error`;
  return (
    <div className={cn("grid gap-3", className)}>
      {!open && (
        <Button type="button" variant="outline" className="h-11 w-full font-bold md:h-10" onClick={() => setOpen(true)}>
          {copy.gas.report}
        </Button>
      )}
      {open && (
        <form
          aria-label={copy.gas.report}
          className={cn("grid gap-4", twoStep && "rounded-2xl bg-tile p-4")}
          onSubmit={submit}
          noValidate
        >
          {space === undefined && (
            <div className="grid gap-2">
              <Label htmlFor={spaceId}>{copy.gas.reportSpace}</Label>
              <NativeSelect
                id={spaceId}
                value={where}
                className="bg-background"
                onChange={(e) => setWhere(e.target.value)}
              >
                <option value="">{copy.gas.chooseSpace}</option>
                {spaces.map((s) => (
                  <option key={s.id} value={s.id}>
                    {s.name}
                  </option>
                ))}
              </NativeSelect>
            </div>
          )}
          <fieldset className="grid gap-2">
            <legend className="mb-2 text-sm font-medium">{copy.gas.reportGases}</legend>
            {gases.map((g) => (
              <div key={g.id} className="flex min-h-9 items-center gap-2">
                <Checkbox
                  id={`${id}-gas-${g.id}`}
                  checked={picked.has(g.id)}
                  onCheckedChange={(c) => toggle(g.id, c === true)}
                />
                <Label htmlFor={`${id}-gas-${g.id}`} className="font-normal">
                  {g.name}
                </Label>
              </div>
            ))}
          </fieldset>
          <div className="grid gap-2">
            <Label htmlFor={noteId}>{copy.gas.reportNote}</Label>
            <Textarea
              id={noteId}
              value={note}
              rows={3}
              className="bg-background"
              aria-describedby={hintId}
              onChange={(e) => setNote(e.target.value)}
            />
            <p id={hintId} className="text-xs text-muted-foreground">
              {copy.gas.reportNoteHint}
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
              {copy.gas.continueToSign}
            </Button>
            {twoStep && (
              <Button type="button" variant="ghost" onClick={reset}>
                {copy.gas.cancel}
              </Button>
            )}
          </div>
        </form>
      )}
      {last !== null && (
        <div aria-live="polite">
          <h3 className="sr-only">{copy.gas.lastOutcome}</h3>
          <Outcome event={last} refusal={refusal} />
        </div>
      )}
      {dialog}
    </div>
  );
}
