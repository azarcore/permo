// Plain words for a recorded outcome. The server decides; this only says
// what it recorded. A recorded error carries just its name
// (`permo_events::error_name`), so the facts it does not carry (the roles a
// step needs, the permit's state) come from the caller, read from other
// server data (the catalog's approvals, the permit view), when it has them.

import type { Decision, Outcome } from "../api/events";
import { copy } from "../copy";

export interface ExplainContext {
  /** The decision recorded with the event (`Blocked`, `ControlsNotConfirmed`). */
  decision?: Decision | null;
  /** For `Forbidden`: the roles the packs allow to take this step. */
  neededRoles?: readonly string[];
  /** For `InvalidTransition`: the permit's state as the caller last saw it. */
  fromState?: string;
  /** The transition name of the action, when it was one. */
  transition?: string;
}

export interface Explanation {
  title: string;
  details: string[];
  /** The help answer's key: the error name, "generic" for one this client does not know, none for success. */
  helpKey: string | undefined;
}

function lookup(table: Record<string, string>, code: string): string | undefined {
  return Object.hasOwn(table, code) ? table[code] : undefined;
}

function errorDetails(code: string, ctx: ExplainContext): string[] {
  const details: string[] = [];
  switch (code) {
    case "Forbidden":
      if (ctx.neededRoles === undefined) details.push(copy.outcome.askAdmin);
      else if (ctx.neededRoles.length === 0) details.push(copy.outcome.noRole);
      else details.push(copy.outcome.neededRoles(ctx.neededRoles));
      break;
    case "InvalidTransition":
      if (ctx.fromState !== undefined) details.push(copy.outcome.fromState(ctx.fromState));
      if (ctx.transition !== undefined) details.push(copy.outcome.step(ctx.transition));
      break;
    case "Blocked":
      for (const r of ctx.decision?.reasons ?? []) details.push(r.message);
      break;
    case "ControlsNotConfirmed": {
      const kinds = ctx.decision?.controls.map((c) => c.kind) ?? [];
      if (kinds.length > 0) details.push(copy.outcome.requiredControls(kinds));
      break;
    }
  }
  const hint = lookup(copy.outcome.hints, code);
  if (hint !== undefined) details.push(hint);
  return details;
}

export function explain(outcome: Outcome, ctx: ExplainContext = {}): Explanation {
  switch (outcome.result) {
    case "ok":
      return { title: copy.outcome.done, details: [], helpKey: undefined };
    case "state":
      return { title: copy.outcome.doneState(outcome.state), details: [], helpKey: undefined };
    case "error": {
      const title = lookup(copy.outcome.errors, outcome.error);
      if (title === undefined) {
        return {
          title: copy.outcome.unknownTitle,
          details: [copy.outcome.unknownCode(outcome.error)],
          helpKey: "generic",
        };
      }
      return { title, details: errorDetails(outcome.error, ctx), helpKey: outcome.error };
    }
  }
  // An outcome shape this client does not know: never read as success.
  const result = String((outcome as { result?: unknown }).result);
  return { title: copy.outcome.unknownTitle, details: [copy.outcome.unknownCode(result)], helpKey: "generic" };
}
