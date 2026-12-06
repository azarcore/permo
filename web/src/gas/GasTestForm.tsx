// "Record gas test": a gas tester (or site admin) records what the
// instrument read in one room, then signs. When the gas pack marks floors,
// a level or the site may be chosen too: that test clears the floor
// marking only (each room needs its own pass, and it is never evidence). Each reading is checked as
// it is typed: a reading outside its gas's limits is flagged before signing
// (the test is still recorded, as a fail: the server judges it), and one the
// server would refuse (not a plain decimal with at most three decimals)
// stops the form before any signing. A gas left empty is not read.

import { useId, useState, type FormEvent } from "react";

import { Button } from "@/components/ui/button";
import { Card } from "@/components/ui/card";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { NativeSelect } from "@/components/ui/native-select";
import { cn } from "@/lib/utils";

import { api, apiPath } from "../api/client";
import { isEventOf, type Recorded } from "../api/events";
import type { GasView, SpaceView } from "../api/queries";
import { SOFT_CARD } from "../app/soft";
import { copy } from "../copy";
import { Outcome } from "../outcome/Outcome";
import { SECTION_TITLE } from "../permits/section";
import { floorIds, gasName, gasNames, outOfLimit, parseReading, safeRange, testableFloors, useGasSign } from "./model";

type Problem = { field: string; text: string };

export function GasTestForm({
  site,
  view,
  spaces,
}: {
  site: string;
  view: GasView;
  /** The site model's spaces (for names). */
  spaces: readonly SpaceView[];
}) {
  const id = useId();
  const { sign, dialog, last, refusal } = useGasSign(site);
  const [space, setSpace] = useState("");
  const [instrument, setInstrument] = useState("");
  const [readings, setReadings] = useState<Record<string, string>>({});
  const [problems, setProblems] = useState<Problem[]>([]);

  const names = new Map(spaces.map((s) => [s.id, s.name]));
  const floorSet = floorIds(spaces);
  // Rooms: the view's spaces that are not floors (a floor marking it lists
  // is offered with the floors).
  const rooms = view.spaces.filter((a) => !floorSet.has(a.space));
  const floors = testableFloors(view, spaces);
  const floorChosen = floorSet.has(space);
  const field = (name: string) => `${id}-${name}`;
  const problemId = (name: string) => `${id}-${name}-problem`;
  const problemOf = (name: string) => problems.find((p) => p.field === name);

  function submit(e: FormEvent<HTMLFormElement>) {
    e.preventDefault();
    const found: Problem[] = [];
    if (space === "") found.push({ field: "space", text: copy.gas.missingSpace });
    if (instrument.trim() === "") found.push({ field: "instrument", text: copy.gas.missingInstrument });
    const body: Record<string, string> = {};
    for (const g of view.gases) {
      const text = (readings[g.id] ?? "").trim();
      if (text === "") continue;
      if (parseReading(text) === null) found.push({ field: `gas-${g.id}`, text: copy.gas.badReading(g.name) });
      else body[g.id] = text;
    }
    if (found.length === 0 && Object.keys(body).length === 0) {
      found.push({ field: `gas-${view.gases[0]?.id ?? ""}`, text: copy.gas.noReadings });
    }
    setProblems(found);
    if (found.length > 0) {
      document.getElementById(field(found[0]?.field ?? ""))?.focus();
      return;
    }
    // What was typed stays until the test is recorded: a cancelled or failed
    // signing keeps it for another try.
    void sign("record_gas_test", (sig) =>
      api.post<Recorded>(apiPath`/api/sites/${site}/gas-tests`, {
        space,
        instrument: instrument.trim(),
        readings: body,
        ...sig,
      }),
    ).then((result) => {
      if (result.kind === "ok") {
        // The same detector usually tests the next space.
        setSpace("");
        setReadings({});
      }
    });
  }

  // The recorded test's result, once the gas view has it.
  const recordedId = last !== null && isEventOf("gas_test_recorded", last) ? last.test : null;
  const recordedTest = recordedId === null ? undefined : view.tests.find((t) => t.id === recordedId);
  const gasLabel = gasNames(view);

  const headingId = `${id}-title`;
  return (
    <Card className={cn(SOFT_CARD, "gap-4 p-5")}>
      <div className="grid gap-1">
        <h2 id={headingId} className={SECTION_TITLE}>
          {copy.gas.record}
        </h2>
        <p className="text-sm text-muted-foreground">{copy.gas.recordIntro}</p>
      </div>
      <form aria-labelledby={headingId} className="grid gap-4" onSubmit={submit} noValidate>
        <div className="grid gap-2">
          <Label htmlFor={field("space")}>{copy.gas.space}</Label>
          <NativeSelect
            id={field("space")}
            value={space}
            className="bg-background"
            aria-invalid={problemOf("space") !== undefined || undefined}
            aria-describedby={
              [floorChosen ? `${id}-floor-note` : null, problemOf("space") !== undefined ? problemId("space") : null]
                .filter(Boolean)
                .join(" ") || undefined
            }
            onChange={(e) => setSpace(e.target.value)}
          >
            <option value="">{copy.gas.chooseSpace}</option>
            {floors.length === 0 ? (
              rooms.map((a) => (
                <option key={a.space} value={a.space}>
                  {names.get(a.space) ?? a.space}
                </option>
              ))
            ) : (
              <>
                <optgroup label={copy.gas.rooms}>
                  {rooms.map((a) => (
                    <option key={a.space} value={a.space}>
                      {names.get(a.space) ?? a.space}
                    </option>
                  ))}
                </optgroup>
                <optgroup label={copy.gas.floors}>
                  {floors.map((s) => (
                    <option key={s.id} value={s.id}>
                      {s.name}
                    </option>
                  ))}
                </optgroup>
              </>
            )}
          </NativeSelect>
          {floorChosen && (
            <p id={`${id}-floor-note`} className="text-xs font-semibold">
              {copy.gas.floorTestNote}
            </p>
          )}
        </div>
        <div className="grid gap-2">
          <Label htmlFor={field("instrument")}>{copy.gas.instrument}</Label>
          <Input
            id={field("instrument")}
            value={instrument}
            autoComplete="off"
            className="bg-background"
            aria-invalid={problemOf("instrument") !== undefined || undefined}
            aria-describedby={[`${id}-instrument-hint`, problemOf("instrument") && problemId("instrument")]
              .filter(Boolean)
              .join(" ")}
            onChange={(e) => setInstrument(e.target.value)}
          />
          <p id={`${id}-instrument-hint`} className="text-xs text-muted-foreground">
            {copy.gas.instrumentHint}
          </p>
        </div>
        <fieldset className="grid gap-3">
          <legend className="mb-1 text-sm font-medium">{copy.gas.readings}</legend>
          <p className="-mt-1 text-xs text-muted-foreground">{copy.gas.readingsHint}</p>
          {view.gases.map((g) => {
            const name = `gas-${g.id}`;
            const value = readings[g.id] ?? "";
            const parsed = parseReading(value);
            const flagged = parsed !== null && outOfLimit(g, parsed);
            const problem = problemOf(name);
            const describedBy = [
              `${id}-${name}-range`,
              flagged ? `${id}-${name}-flag` : null,
              problem !== undefined ? problemId(name) : null,
            ]
              .filter(Boolean)
              .join(" ");
            return (
              <div key={g.id} className="grid gap-1.5">
                <Label htmlFor={field(name)}>{copy.gas.readingLabel(g.name, g.unit)}</Label>
                <Input
                  id={field(name)}
                  value={value}
                  inputMode="decimal"
                  autoComplete="off"
                  className="bg-background"
                  aria-invalid={problem !== undefined || undefined}
                  aria-describedby={describedBy}
                  onChange={(e) => setReadings((r) => ({ ...r, [g.id]: e.target.value }))}
                />
                <p id={`${id}-${name}-range`} className="text-xs text-muted-foreground">
                  {copy.gas.safeRange(safeRange(g))}
                </p>
                {flagged && (
                  // Out of limit: an ink bar and weight, never a verdict colour.
                  <p id={`${id}-${name}-flag`} className="border-l-4 border-foreground pl-2 text-sm font-semibold">
                    {copy.gas.outOfLimit(safeRange(g))}
                  </p>
                )}
              </div>
            );
          })}
        </fieldset>
        {problems.length > 0 && (
          <div role="alert" className="border-l-4 border-foreground pl-2 text-sm font-semibold">
            <ul className="grid gap-1">
              {problems.map((p) => (
                <li key={p.field + p.text} id={problemId(p.field)}>
                  {p.text}
                </li>
              ))}
            </ul>
          </div>
        )}
        <Button type="submit" className="w-fit font-bold">
          {copy.gas.continueToSign}
        </Button>
      </form>
      {last !== null && (
        <div aria-live="polite" className="grid gap-2">
          <h3 className="sr-only">{copy.gas.lastOutcome}</h3>
          <Outcome event={last} refusal={refusal} />
          {recordedTest !== undefined && (
            <p className="text-sm font-semibold">
              {recordedTest.id}: {copy.gas.result[recordedTest.outcome.result] ?? recordedTest.outcome.result}
              {recordedTest.outcome.result === "fail" &&
                ` · ${copy.gas.failedGases(recordedTest.outcome.failed.map((x) => gasName(gasLabel, x)).join(", "))}`}
              {recordedTest.outcome.result === "incomplete" &&
                ` · ${copy.gas.missingGases(recordedTest.outcome.missing.map((x) => gasName(gasLabel, x)).join(", "))}`}
            </p>
          )}
        </div>
      )}
      {dialog}
    </Card>
  );
}
