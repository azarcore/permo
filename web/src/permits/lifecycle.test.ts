import { describe, expect, it } from "vitest";

import type { CatalogView, PermitView, SpaceView } from "../api/queries";
import { PERMIT_STATES } from "../copy";
import { lifecycle, permitTitle, stepStatuses, waitingOn } from "./lifecycle";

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
    for (const state of ["closed", "expired"]) {
      expect(stepStatuses(state, false), state).toEqual(["done", "skipped", "done", "current"]);
    }
    // awaiting_close is still on the Active step (see lifecycle), so Closed is not yet reached.
    expect(stepStatuses("awaiting_close", false)).toEqual(["done", "skipped", "current", "todo"]);
  });
  it("closed_approved_permit_marks_all_done", () => {
    for (const state of ["closed", "expired"]) {
      expect(stepStatuses(state, true), state).toEqual(["done", "done", "done", "current"]);
    }
  });
  it("rejected_and_cancelled_mark_only_what_they_reached", () => {
    expect(stepStatuses("rejected", false)).toEqual(["done", "skipped", "todo", "current"]);
    expect(stepStatuses("cancelled", true)).toEqual(["done", "done", "todo", "current"]);
  });
  it("active_overridden_unapproved", () => {
    expect(stepStatuses("active_overridden", false)).toEqual(["done", "skipped", "current", "todo"]);
  });
  it("unknown_state_all_todo", () => {
    expect(stepStatuses("nonsense", true)).toEqual(["todo", "todo", "todo", "todo"]);
  });
});
