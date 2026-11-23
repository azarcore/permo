import { describe, expect, it } from "vitest";

import type { CatalogView, PermitView, SpaceView } from "../api/queries";
import { PERMIT_STATES } from "../copy";
import type { EventBody } from "../api/events";
import {
  isWaitingOnCaller,
  lifecycle,
  permitTitle,
  reachedActive,
  skippedByOverride,
  stepStatuses,
  waitingOn,
} from "./lifecycle";

const room = (name: string) => ({ id: name, name, parent: null, level: false, tags: [] }) as unknown as SpaceView;

const catalog = {
  permit_types: [{ id: "hot", work_type: "hot", approvals: { approve: ["area-authority", "issuer"], issue: ["issuer"] } }],
  controls: [{ kind: "fire-watch", confirm_role: "fire-watch" }],
} as unknown as CatalogView;

const permit = (extra: Partial<PermitView>) =>
  ({ id: "P-1", permit_type: "hot", allowed_transitions: [], can_confirm: [], ...extra }) as unknown as PermitView;

describe("lifecycle", () => {
  it("maps_every_known_state", () => {
    const expected: Record<string, [string, string | null]> = {
      draft: ["requested", null],
      requested: ["requested", null],
      approved: ["approved", null],
      approved_blocked: ["approved", "blocked"],
      active: ["active", null],
      active_overridden: ["active", "overridden"],
      suspended: ["active", "suspended"],
      suspended_system: ["active", "suspended_system"],
      awaiting_close: ["active", "closing"],
      closed: ["closed", null],
      expired: ["closed", "expired"],
      rejected: ["closed", "rejected"],
      cancelled: ["closed", "cancelled"],
    };
    expect(Object.keys(expected).sort()).toEqual([...PERMIT_STATES].sort());
    for (const [state, [step, mark]] of Object.entries(expected)) {
      expect(lifecycle(state)).toEqual({ step, mark });
    }
  });

  it("unknown_state_marks_nothing_done", () => {
    expect(lifecycle("future_state")).toEqual({ step: null, mark: null });
    expect(lifecycle("constructor")).toEqual({ step: null, mark: null });
  });

  it("title_variants", () => {
    expect(permitTitle("Hot work", [room("Level 2 office")], "SHOT-1")).toBe("Hot work in the level 2 office");
    expect(permitTitle("Hot work", [room("Level 2 office"), room("B"), room("C")], "SHOT-1")).toBe(
      "Hot work in the level 2 office and 2 more",
    );
    expect(permitTitle("Hot work", [], "SHOT-1")).toBe("Hot work, permit SHOT-1");
  });

  it("waiting_on_you_and_nothing", () => {
    const p = permit({ allowed_transitions: ["approve", "issue"] });
    expect(waitingOn(p, ["issuer", "requester"], catalog)).toEqual({ kind: "you", roles: ["issuer"] });
    // None of the caller's roles is listed: all of the caller's roles.
    expect(waitingOn(p, ["requester"], catalog)).toEqual({ kind: "you", roles: ["requester"] });
    expect(waitingOn(permit({}), ["issuer"], catalog)).toEqual({ kind: "nothing" });
    expect(waitingOn(permit({ can_confirm: ["fire-watch"] }), ["fire-watch", "x"], catalog)).toEqual({
      kind: "you",
      roles: ["fire-watch"],
    });
  });
});

describe("stepStatuses", () => {
  it("closed_unapproved_permit_marks_no_approval", () => {
    // An unapproved permit only gets here through an override, so it ran.
    for (const state of ["closed", "expired"]) {
      expect(stepStatuses(state, false, true), state).toEqual(["done", "skipped", "done", "current"]);
    }
    // awaiting_close is still on the Active step (see lifecycle), so Closed is not yet reached.
    expect(stepStatuses("awaiting_close", false)).toEqual(["done", "skipped", "current", "todo"]);
  });
  it("closed_approved_permit_marks_all_done", () => {
    for (const state of ["closed", "expired"]) {
      expect(stepStatuses(state, true, true), state).toEqual(["done", "done", "done", "current"]);
    }
  });
  it("rejected_and_cancelled_mark_only_what_they_reached", () => {
    expect(stepStatuses("rejected", false)).toEqual(["done", "skipped", "todo", "current"]);
    expect(stepStatuses("cancelled", true)).toEqual(["done", "done", "todo", "current"]);
  });
  it("active_overridden_unapproved", () => {
    expect(stepStatuses("active_overridden", false)).toEqual(["done", "skipped", "current", "todo"]);
  });
  it("expired_from_approved_does_not_claim_active", () => {
    // The clock expires an approved permit that was never issued; it can then be closed.
    for (const state of ["expired", "closed"]) {
      expect(stepStatuses(state, true, false), state).toEqual(["done", "done", "todo", "current"]);
      expect(stepStatuses(state, true), state).toEqual(["done", "done", "todo", "current"]);
    }
  });
  it("expired_after_running_marks_active_done", () => {
    for (const state of ["expired", "closed"]) {
      expect(stepStatuses(state, true, true), state).toEqual(["done", "done", "done", "current"]);
    }
  });
  it("skipped_by_override_needs_the_permit_to_have_run", () => {
    expect(skippedByOverride("active_overridden")).toBe(true);
    expect(skippedByOverride("closed", true)).toBe(true);
    expect(skippedByOverride("closed", false)).toBe(false);
    expect(skippedByOverride("rejected")).toBe(false);
  });
  it("unknown_state_all_todo", () => {
    expect(stepStatuses("nonsense", true)).toEqual(["todo", "todo", "todo", "todo"]);
  });
});

describe("reachedActive", () => {
  const transitioned = (permit: string, state: string) =>
    ({
      kind: "permit_transitioned",
      by: "u",
      permit,
      transition: { name: "issue" },
      now: "",
      outcome: { result: "state", state },
      decision: null,
      rechecks: [],
      signature: null,
    }) as unknown as EventBody;
  const refused = {
    kind: "permit_transitioned",
    by: "u",
    permit: "P-1",
    transition: { name: "issue" },
    now: "",
    outcome: { result: "error", error: "Blocked" },
    decision: null,
    rechecks: [],
    signature: null,
  } as unknown as EventBody;

  it("from_the_current_state_or_a_recorded_running_state", () => {
    expect(reachedActive("suspended", true, [], "P-1")).toBe(true);
    expect(reachedActive("expired", true, [], "P-1")).toBe(false);
    expect(reachedActive("expired", true, [transitioned("P-1", "active")], "P-1")).toBe(true);
    expect(reachedActive("closed", true, [transitioned("P-1", "awaiting_close")], "P-1")).toBe(true);
    // Another permit's run, a refusal or a non-running state is no evidence.
    expect(reachedActive("expired", true, [transitioned("P-2", "active")], "P-1")).toBe(false);
    expect(reachedActive("expired", true, [refused], "P-1")).toBe(false);
    expect(reachedActive("expired", true, [transitioned("P-1", "approved")], "P-1")).toBe(false);
  });
  it("unapproved_closed_or_expired_ran_by_override", () => {
    expect(reachedActive("closed", false, [], "P-1")).toBe(true);
    expect(reachedActive("expired", false, [], "P-1")).toBe(true);
    expect(reachedActive("rejected", false, [], "P-1")).toBe(false);
    expect(reachedActive("cancelled", false, [], "P-1")).toBe(false);
  });
});

describe("isWaitingOnCaller", () => {
  it("a_transition_or_a_control_to_confirm", () => {
    expect(isWaitingOnCaller(permit({ allowed_transitions: ["approve"] }))).toBe(true);
    expect(isWaitingOnCaller(permit({ can_confirm: ["fire-watch"] }))).toBe(true);
    expect(isWaitingOnCaller(permit({}))).toBe(false);
  });
});
