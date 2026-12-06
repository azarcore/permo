// Plain-word rephrasing of the server's decision reasons. Display only: it
// never adds, drops or infers a reason; every input lands in exactly one line.

import type { Reason } from "../api/events";
import type { AreaView, PermitView } from "../api/queries";
import { copy, localName } from "../copy";

export interface PhraseContext {
  permits: ReadonlyMap<string, PermitView>;
  workTypes: ReadonlyMap<string, string>;
  areas: ReadonlyMap<string, AreaView>; // by area id; a related id is bare or "area:"-prefixed
  requestedWorkType?: string;
  systems?: ReadonlyMap<string, string>; // system id -> name (GET /isolations); the id when absent
}

export interface ReasonLine {
  text: string;
  reasons: Reason[];
  permit?: string;
  /** Help key of the line's first reason: its family, or "generic". */
  helpKey: string;
}

export type ReasonFamily =
  | "invalid-input"
  | "unknown-work-type"
  | "unknown-hazard"
  | "no-level-data"
  | "hazard"
  | "matrix-forbidden"
  | "matrix-conditional"
  | "area-closed"
  | "constraint-failure"
  | "control-missing"
  | "control-expired"
  | "system-locked-out"
  | "atmosphere-unsafe";

// Wire code (exact) or code prefix (ending in ":") for each family.
const FAMILY_CODES: readonly (readonly [string, ReasonFamily])[] = [
  ["invalid-input", "invalid-input"],
  ["unknown-work-type", "unknown-work-type"],
  ["unknown-hazard", "unknown-hazard"],
  ["no-level-data", "no-level-data"],
  ["hazard:", "hazard"],
  ["matrix:forbidden", "matrix-forbidden"],
  ["matrix:conditional", "matrix-conditional"],
  ["area-closed", "area-closed"],
  ["constraint-failure:", "constraint-failure"],
  ["control-missing:", "control-missing"],
  ["control-expired:", "control-expired"],
  ["system-locked-out:", "system-locked-out"],
  ["atmosphere-unsafe:", "atmosphere-unsafe"],
];

export const REASON_FAMILIES: readonly ReasonFamily[] = FAMILY_CODES.map(([, f]) => f);

/** The family of a reason wire code; undefined for a code this client has not seen. */
export function familyOf(code: string): ReasonFamily | undefined {
  return FAMILY_CODES.find(([k]) => (k.endsWith(":") ? code.startsWith(k) : code === k))?.[1];
}

function helpKeyOf(reasons: readonly Reason[]): string {
  const first = reasons[0];
  return (first === undefined ? undefined : familyOf(first.code)) ?? "generic";
}

const INPUT_ERRORS = new Set(["invalid-input", "unknown-work-type", "unknown-hazard", "no-level-data"]);

export function hazardWords(tag: string): string {
  return tag.replace(/-/g, " ");
}

/** The id of the first related `<kind>:<id>`, if any. */
function relatedId(reason: Reason, kind: string): string | undefined {
  const prefix = `${kind}:`;
  const hit = reason.related.find((r) => r.startsWith(prefix));
  return hit === undefined ? undefined : hit.slice(prefix.length);
}

/** The area a related id names: bare or `area:`-prefixed, preferring one in `ctx.areas`. */
function areaIdOf(reason: Reason, ctx: PhraseContext): string | undefined {
  const ids = reason.related.map((r) => (r.startsWith("area:") ? r.slice("area:".length) : r));
  return ids.find((id) => ctx.areas.has(id)) ?? ids.find((_, i) => reason.related[i]?.startsWith("area:")) ?? ids[0];
}

function workTypeOf(permitId: string, ctx: PhraseContext): string | undefined {
  const wt = ctx.permits.get(permitId)?.work_type;
  return wt === undefined ? undefined : (ctx.workTypes.get(wt) ?? localName(wt));
}

function lowerFirst(s: string): string {
  return s.charAt(0).toLowerCase() + s.slice(1);
}

function upperFirst(s: string): string {
  return s.charAt(0).toUpperCase() + s.slice(1);
}

function hazardLine(reasons: Reason[], permitId: string | undefined, ctx: PhraseContext): ReasonLine {
  const tags = reasons.map((r) => hazardWords(r.code.slice("hazard:".length))).join(", ");
  if (permitId === undefined) {
    return { text: copy.reasons.hazardOnly(tags), reasons, helpKey: "hazard" };
  }
  const work = workTypeOf(permitId, ctx);
  const head = work === undefined ? copy.reasons.underWayId(permitId) : copy.reasons.underWay(work, permitId);
  return { text: `${head} ${copy.reasons.hazards(tags)}`, reasons, permit: permitId, helpKey: "hazard" };
}

function splitOnce(s: string): [string, string] {
  const i = s.indexOf(":");
  return i < 0 ? [s, ""] : [s.slice(0, i), s.slice(i + 1)];
}

function singleText(reason: Reason, ctx: PhraseContext): Omit<ReasonLine, "helpKey"> {
  const { code } = reason;
  const c = copy.reasons;
  if (code === "matrix:forbidden" || code === "matrix:conditional") {
    const permitId = relatedId(reason, "permit");
    const a = ctx.requestedWorkType ?? c.thisWork;
    let b: string = c.otherWork;
    if (permitId !== undefined) {
      b = `${lowerFirst(workTypeOf(permitId, ctx) ?? c.otherWork)} (${permitId})`;
    }
    const text = code === "matrix:forbidden" ? c.forbidden(a, b) : c.conditional(a, b);
    return { text, reasons: [reason], ...(permitId === undefined ? {} : { permit: permitId }) };
  }
  if (code === "area-closed") {
    const areaId = areaIdOf(reason, ctx);
    if (areaId === undefined) return { text: reason.message, reasons: [reason] };
    return { text: c.areaClosed(ctx.areas.get(areaId)?.label || areaId), reasons: [reason] };
  }
  if (code.startsWith("control-missing:")) {
    return { text: c.controlMissing(hazardWords(code.slice("control-missing:".length))), reasons: [reason] };
  }
  if (code.startsWith("control-expired:")) {
    return {
      text: c.controlExpired(upperFirst(hazardWords(code.slice("control-expired:".length)))),
      reasons: [reason],
    };
  }
  if (code.startsWith("system-locked-out:")) {
    const [system = "", certificates = ""] = splitOnce(code.slice("system-locked-out:".length));
    const name = ctx.systems?.get(system) ?? system;
    return { text: c.systemLockedOut(name, certificates.split(",").join(", ")), reasons: [reason] };
  }
  if (code.startsWith("atmosphere-unsafe:")) {
    return { text: c.atmosphereUnsafe(reason.message), reasons: [reason] };
  }
  if (code.startsWith("constraint-failure:")) {
    return { text: c.constraint(code.slice("constraint-failure:".length)), reasons: [reason] };
  }
  if (INPUT_ERRORS.has(code)) {
    return { text: c.cannotCheck(reason.message), reasons: [reason] };
  }
  return { text: reason.message, reasons: [reason] };
}

function single(reason: Reason, ctx: PhraseContext): ReasonLine {
  return { ...singleText(reason, ctx), helpKey: helpKeyOf([reason]) };
}

/**
 * A line's case facts for its help sheet: the line, then each server message
 * the screen shows under it (once each, none repeating the line).
 */
export function lineFacts(line: ReasonLine): string[] {
  const facts = [line.text];
  for (const r of line.reasons) if (!facts.includes(r.message)) facts.push(r.message);
  return facts;
}

export function phraseReasons(reasons: readonly Reason[], ctx: PhraseContext): ReasonLine[] {
  // Slots keep the order of each group's first reason.
  const slots: ({ permit: string; reasons: Reason[] } | { reason: Reason })[] = [];
  const groups = new Map<string, Reason[]>();
  for (const reason of reasons) {
    if (reason.code.startsWith("hazard:")) {
      const permitId = relatedId(reason, "permit");
      if (permitId !== undefined) {
        const g = groups.get(permitId);
        if (g) {
          g.push(reason);
        } else {
          const fresh = [reason];
          groups.set(permitId, fresh);
          slots.push({ permit: permitId, reasons: fresh });
        }
        continue;
      }
    }
    slots.push({ reason });
  }
  return slots.map((s) => {
    if ("permit" in s) return hazardLine(s.reasons, s.permit, ctx);
    return s.reason.code.startsWith("hazard:") ? hazardLine([s.reason], undefined, ctx) : single(s.reason, ctx);
  });
}
