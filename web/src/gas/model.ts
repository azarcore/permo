// Reading the gas view for display: gas names and safe ranges in words, a
// typed reading checked against its limits (a hint before signing only:
// the server judges every test), each leaf space's air, the unsafe spaces
// the map marks, and the signed gas actions' shared plumbing. What is safe,
// and what is allowed, is the server's.

import { useQueryClient } from "@tanstack/react-query";
import { useCallback, useState } from "react";

import type { EventBody, TrainingRefusal } from "../api/events";
import { keys } from "../api/keys";
import type { GasDefView, GasView, PermitView, SpaceAtmosphereView, SpaceView } from "../api/queries";
import { copy } from "../copy";
import { useSignedAction, type SendSigned, type SignedResult } from "../sign/useSignedAction";

/** A reading as the server accepts it: digits, then at most three decimals. */
const READING = /^\d+(?:\.\d{1,3})?$/;

/**
 * A typed reading in thousandths, or null when the server would refuse it
 * (empty, negative, an exponent, more than three decimals, too large,
 * anything else).
 */
export function parseReading(text: string): bigint | null {
  const t = text.trim();
  if (!READING.test(t)) return null;
  const [whole = "0", frac = ""] = t.split(".");
  const value = BigInt(whole) * 1000n + BigInt(frac.padEnd(3, "0"));
  // The server holds thousandths in an i64.
  return value > I64_MAX ? null : value;
}

const I64_MAX = 9223372036854775807n;

/** Gas id → name. */
export function gasNames(view: GasView | undefined): ReadonlyMap<string, string> {
  return new Map((view?.gases ?? []).map((g) => [g.id, g.name]));
}

/** A gas's name, else its id. */
export function gasName(names: ReadonlyMap<string, string>, id: string): string {
  return names.get(id) ?? id;
}

/** The safe range in words: "at least 19.5 and at most 23.5 % vol", "below 10 % LEL". */
export function safeRange(gas: GasDefView): string {
  const g = copy.gas;
  const parts: string[] = [];
  if (gas.low != null) parts.push(gas.low.inclusive ? g.limitAtLeast(gas.low.value) : g.limitAbove(gas.low.value));
  if (gas.high != null) parts.push(gas.high.inclusive ? g.limitAtMost(gas.high.value) : g.limitBelow(gas.high.value));
  return `${parts.join(g.limitJoin)} ${gas.unit}`;
}

/**
 * Whether a reading (thousandths) is outside the gas's limits: below the low
 * limit (or at it, when the limit value itself does not pass), above the
 * high one likewise. A limit whose value cannot be read flags the reading
 * (never a silent pass).
 */
export function outOfLimit(gas: GasDefView, reading: bigint): boolean {
  const low = gas.low == null ? undefined : parseReading(gas.low.value);
  const high = gas.high == null ? undefined : parseReading(gas.high.value);
  if (low === null || high === null) return true;
  if (low !== undefined && gas.low != null && (gas.low.inclusive ? reading < low : reading <= low)) return true;
  if (high !== undefined && gas.high != null && (gas.high.inclusive ? reading > high : reading >= high)) return true;
  return false;
}

/** Each leaf space's air, by space id. */
export function atmospheres(view: GasView | undefined): ReadonlyMap<string, SpaceAtmosphereView> {
  return new Map((view?.spaces ?? []).map((a) => [a.space, a]));
}

/** The leaf spaces whose air is unsafe now: the map marks these. */
export function unsafeSpaces(view: GasView | undefined): ReadonlySet<string> {
  return new Set((view?.spaces ?? []).filter((a) => a.state === "unsafe").map((a) => a.space));
}

/**
 * The gases that made a space unsafe, by id, from its sources: the out-of-
 * limit gases of each failed (or incomplete) test, and the gases of each
 * report. In first-seen order, each once.
 */
export function unsafeGases(view: GasView | undefined, atmosphere: SpaceAtmosphereView): string[] {
  const tests = new Map((view?.tests ?? []).map((t) => [t.id, t]));
  const reports = new Map((view?.reports ?? []).map((r) => [r.id, r]));
  const defs = new Map((view?.gases ?? []).map((g) => [g.id, g]));
  const out: string[] = [];
  for (const id of atmosphere.sources) {
    const test = tests.get(id);
    if (test !== undefined) {
      if (test.outcome.result === "fail") out.push(...test.outcome.failed);
      else if (test.outcome.result === "incomplete") {
        // An incomplete test adds the gases whose reading failed.
        for (const [gas, text] of Object.entries(test.readings)) {
          const def = defs.get(gas);
          const value = parseReading(text);
          if (def !== undefined && value !== null && outOfLimit(def, value)) out.push(gas);
        }
      }
    }
    out.push(...(reports.get(id)?.gases ?? []));
  }
  return [...new Set(out)];
}

/** The ids of `space` and every space above it. */
function selfAndAncestors(space: string, byId: ReadonlyMap<string, SpaceView>): string[] {
  const out: string[] = [];
  const seen = new Set<string>();
  let at: string | null | undefined = space;
  while (at !== null && at !== undefined && !seen.has(at)) {
    seen.add(at);
    out.push(at);
    at = byId.get(at)?.parent;
  }
  return out;
}

/**
 * The air at `space`, in the view's order: of the spaces at or beneath it
 * (a leaf: itself; a level: its rooms and its own floor marking), and the
 * floor marking of a level or the site above it while that is unsafe (work
 * in a room of a marked floor stays blocked until the floor passes).
 */
export function atmospheresIn(
  view: GasView,
  space: string,
  spaces: readonly SpaceView[],
): SpaceAtmosphereView[] {
  const byId = new Map(spaces.map((s) => [s.id, s]));
  const above = selfAndAncestors(space, byId).slice(1);
  return view.spaces.filter(
    (a) => selfAndAncestors(a.space, byId).includes(space) || (above.includes(a.space) && a.state === "unsafe"),
  );
}

/**
 * Whether the active gas pack marks floors: a report on a level or the site
 * marks that floor itself, and levels and the site may be tested.
 */
export function marksFloors(view: GasView | undefined): boolean {
  return view?.mark_floor === true;
}

/** The ids of the spaces with spaces beneath them: the levels and the site (the floors). */
export function floorIds(spaces: readonly SpaceView[]): ReadonlySet<string> {
  return new Set(spaces.flatMap((s) => (s.parent != null ? [s.parent] : [])));
}

/**
 * The floors a gas test may be recorded for, in model order: every level
 * and the site when the pack marks floors; otherwise only a floor already
 * carrying a marking (made under such a pack), so it can still be cleared.
 */
export function testableFloors(view: GasView, spaces: readonly SpaceView[]): SpaceView[] {
  const floors = floorIds(spaces);
  const marked = new Set(view.spaces.map((a) => a.space));
  const all = marksFloors(view);
  return spaces.filter((s) => floors.has(s.id) && (all || marked.has(s.id)));
}

/**
 * Runs one signed gas command through the signing dialog, keeps its
 * recorded outcome (and a training refusal's details) for display, and re-reads what it may have changed
 * (whatever the result: a timed-out send may still have been recorded).
 */
export function useGasSign(site: string) {
  const queryClient = useQueryClient();
  const { run, dialog } = useSignedAction(site);
  const [last, setLast] = useState<EventBody | null>(null);
  const [refusal, setRefusal] = useState<TrainingRefusal | null>(null);
  const sign = useCallback(
    async (action: string, send: SendSigned): Promise<SignedResult> => {
      setLast(null);
      setRefusal(null);
      const result = await run(action, send);
      if (result.event !== undefined) {
        setLast(result.event);
        setRefusal(result.refusal ?? null);
      }
      void queryClient.invalidateQueries({ queryKey: keys.gas(site) });
      void queryClient.invalidateQueries({ queryKey: keys.permits(site) });
      return result;
    },
    [run, queryClient, site],
  );
  return { sign, dialog, last, refusal };
}

/**
 * Whether a pass valid until `until` has run out by `now` (ms): the server
 * said "clear" or "covered" when it answered, but time has passed since and
 * no event says so. A pass whose until equals now is no longer evidence. An
 * until that cannot be read counts as run out (never read as clear).
 */
export function passExpired(until: string | null | undefined, now: number): boolean {
  if (until == null) return false;
  const end = Date.parse(until);
  return Number.isNaN(end) || end <= now;
}

/**
 * The spaces of a permit's work that no passing gas test covers at `now`,
 * from its evidence-linked controls (in id order, each once): those the
 * server listed, and those whose covering pass has run out since. A control
 * whose evidence the server could not give contributes nothing here and is
 * never read as covered either: it shows as unconfirmed.
 */
export function evidenceMissing(permit: PermitView, now: number): string[] {
  const out = new Set<string>();
  for (const c of permit.controls) {
    for (const s of c.evidence?.missing ?? []) out.add(s);
    for (const s of c.evidence?.covered ?? []) if (passExpired(s.until, now)) out.add(s.space);
  }
  return [...out].sort();
}

/**
 * Whether part of a permit's work is outside the mapped rooms, which no gas
 * test can ever cover.
 */
export function evidenceOutside(permit: PermitView): boolean {
  return permit.controls.some((c) => c.evidence?.outside === true);
}
