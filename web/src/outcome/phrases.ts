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
    return { text: copy.reasons.hazardOnly(tags), reasons };
  }
  const work = workTypeOf(permitId, ctx);
  const head = work === undefined ? copy.reasons.underWayId(permitId) : copy.reasons.underWay(work, permitId);
  return { text: `${head} ${copy.reasons.hazards(tags)}`, reasons, permit: permitId };
}

function splitOnce(s: string): [string, string] {
  const i = s.indexOf(":");
  return i < 0 ? [s, ""] : [s.slice(0, i), s.slice(i + 1)];
}

function single(reason: Reason, ctx: PhraseContext): ReasonLine {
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
