// A permit's state as the step bar shows it. Display only: derived from the
// state name alone, never used to decide what anyone may do (the server's
// `allowed_transitions` is the only source of that).

import type { EventBody } from "../api/events";
import type { CatalogView, PermitView, SpaceView } from "../api/queries";

export type Step = "requested" | "approved" | "active" | "closed";
export type SideMark =
  | "blocked"
  | "overridden"
  | "suspended"
  | "suspended_system"
  | "closing"
  | "expired"
  | "rejected"
  | "cancelled";

export const STEPS: readonly Step[] = ["requested", "approved", "active", "closed"];

const TABLE: Record<string, { step: Step; mark: SideMark | null }> = {
  draft: { step: "requested", mark: null },
  requested: { step: "requested", mark: null },
  approved: { step: "approved", mark: null },
  approved_blocked: { step: "approved", mark: "blocked" },
  active: { step: "active", mark: null },
  active_overridden: { step: "active", mark: "overridden" },
  suspended: { step: "active", mark: "suspended" },
  suspended_system: { step: "active", mark: "suspended_system" },
  awaiting_close: { step: "active", mark: "closing" },
  closed: { step: "closed", mark: null },
  expired: { step: "closed", mark: "expired" },
  rejected: { step: "closed", mark: "rejected" },
  cancelled: { step: "closed", mark: "cancelled" },
};

/** Step and side mark for a state; a state this client doesn't know marks nothing. */
export function lifecycle(state: string): { step: Step | null; mark: SideMark | null } {
  const known = Object.hasOwn(TABLE, state) ? TABLE[state] : undefined;
  return known ?? { step: null, mark: null };
}

export type StepStatus = "done" | "current" | "todo" | "skipped";

/**
 * States in which a permit is running (or was, and is now being closed): a
 * recorded outcome with one of these, or the current state being one, shows
 * the permit got to the Active step.
 */
export const RAN_STATES: ReadonlySet<string> = new Set([
  "active",
  "active_overridden",
  "suspended",
  "suspended_system",
  "awaiting_close",
]);

/**
 * One status per step (Requested, Approved, Active, Closed). Approved counts as
 * done only when the server says the permit was approved; a past step the
 * permit never reached is not "done". A permit on the Closed step (closed,
 * expired, rejected, cancelled) shows Active done only when it is known to
 * have run (`reachedActive`): the server's clock also expires permits that
 * were approved but never issued, and an expired permit can be closed. An
 * unknown state is all "todo".
 */
export function stepStatuses(state: string, approved: boolean, reachedActive?: boolean): StepStatus[] {
  const { step } = lifecycle(state);
  if (step === null) return STEPS.map(() => "todo");
  const at = STEPS.indexOf(step);
  return STEPS.map((name, i): StepStatus => {
    if (i === at) return "current";
    if (i > at) return "todo";
    if (name === "approved") return approved ? "done" : "skipped";
    if (name === "active") return reachedActive === true ? "done" : "todo";
    return "done";
  });
}

/** Whether a skipped Approved step was an override (the permit ran) or a plain "not approved". */
export function skippedByOverride(state: string, reachedActive?: boolean): boolean {
  const { step } = lifecycle(state);
  return step === "active" || (step === "closed" && reachedActive === true);
}

/**
 * Whether the permit is known to have reached the Active step: its current
 * state is on that step, or a recorded outcome for it (from the history read
 * of the site log) left it in a running state. Also an unapproved permit that
 * is closed or expired: the server only gets an unapproved permit there
 * through an emergency override (the clock expires approved and running
 * permits; close needs awaiting_close or expired), so it ran. Display only.
 */
export function reachedActive(
  state: string,
  approved: boolean,
  history: readonly EventBody[],
  permit: string,
): boolean {
  if (lifecycle(state).step === "active") return true;
  if (!approved && (state === "closed" || state === "expired")) return true;
  return history.some(
    (e) =>
      "permit" in e &&
      e.permit === permit &&
      "outcome" in e &&
      e.outcome.result === "state" &&
      RAN_STATES.has(e.outcome.state),
  );
}

/** "Hot work in the level 2 office"; "... and 2 more"; with no room "Hot work, permit SHOT-1". */
export function permitTitle(workTypeName: string, rooms: readonly SpaceView[], id: string): string {
  const first = rooms[0];
  if (first === undefined) return `${workTypeName}, permit ${id}`;
  const more = rooms.length - 1;
  return `${workTypeName} in the ${first.name.toLowerCase()}${more > 0 ? ` and ${more} more` : ""}`;
}

export type WaitingOn = { kind: "you"; roles: string[] } | { kind: "nothing" };

/**
 * Whether a permit waits on the caller: the server allows them a transition
 * or a control to confirm. The one predicate for the Overview's "Waiting on
 * you" (count and list) and the permit's own "Waiting on" line.
 */
export function isWaitingOnCaller(p: Pick<PermitView, "allowed_transitions" | "can_confirm">): boolean {
  return p.allowed_transitions.length > 0 || p.can_confirm.length > 0;
}

/**
 * Who acts next, from what the server allows this caller now. The roles are
 * the caller's own that the catalog lists for the first allowed transition
 * (else the caller's roles in general). Nothing allowed: nothing for them.
 */
export function waitingOn(p: PermitView, callerRoles: readonly string[], catalog: CatalogView): WaitingOn {
  if (!isWaitingOnCaller(p)) return { kind: "nothing" };
  const first = p.allowed_transitions[0];
  if (first !== undefined) {
    const needed = catalog.permit_types.find((t) => t.id === p.permit_type)?.approvals[first] ?? [];
    const mine = callerRoles.filter((r) => needed.includes(r));
    return { kind: "you", roles: mine.length > 0 ? mine : [...callerRoles] };
  }
  const kind = p.can_confirm[0];
  if (kind !== undefined) {
    // Only a control to confirm is open: the role is the control's own.
    const role = catalog.controls.find((c) => c.kind === kind)?.confirm_role;
    const mine = callerRoles.filter((r) => r === role);
    return { kind: "you", roles: mine.length > 0 ? mine : [...callerRoles] };
  }
  return { kind: "nothing" };
}

/** States after which a permit is over and no longer blocks anything. Expired
 * and awaiting-close permits still block until closed, so they are not here.
 * One set for the permit list, the map and the Permits count. */
export const ENDED_STATES: ReadonlySet<string> = new Set(["closed", "rejected", "cancelled"]);
