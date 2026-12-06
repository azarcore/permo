import { describe, expect, it } from "vitest";

import type { Decision } from "../api/events";
import { explain } from "./explain";

/**
 * Every error name a recorded outcome can carry: `error_name` in
 * crates/permo-events/src/dto.rs (PermitError and RuntimeError variants)
 * plus the names state.rs records directly (LastAdmin, InvalidPack,
 * SignatureRequired, StatementMismatch, ReauthenticationStale).
 */
const SERVER_ERROR_CODES = [
  "UnknownPermit",
  "UnknownPermitType",
  "Forbidden",
  "InvalidTransition",
  "Blocked",
  "ControlsNotConfirmed",
  "WindowTooLong",
  "InvalidWindow",
  "InvalidOverride",
  "Site",
  "Registry",
  "Engine",
  "Geometry",
  "UnknownArea",
  "LastAdmin",
  "InvalidPack",
  "SignatureRequired",
  "StatementMismatch",
  "ReauthenticationStale",
] as const;

const UNKNOWN_TITLE = explain({ result: "error", error: "NoSuchErrorEver" }).title;

const red: Decision = {
  verdict: "red",
  controls: [],
  reasons: [
    {
      code: "hazard:hot-work",
      source: "core/hot-work",
      message: "Hot work in this space conflicts with permit P-7.",
      related: ["P-7"],
    },
    { code: "area-closed", source: "site", message: "The plant room is closed.", related: [] },
  ],
  evaluated_at: "2026-11-23T10:00:00Z",
  packs: [],
};

describe("explain", () => {
  it.each(SERVER_ERROR_CODES)("explain_covers_every_known_error_code: %s", (code) => {
    const e = explain({ result: "error", error: code });
    expect(e.title).not.toBe(UNKNOWN_TITLE);
    expect(e.title.trim()).not.toBe("");
    // Plain words, not the internal variant name.
    expect(e.title).not.toContain(code);
  });

  it("unknown_error_shows_code_verbatim", () => {
    const e = explain({ result: "error", error: "SomethingNew" });
    expect(e.details.join(" ")).toContain("SomethingNew");
  });

  it("success_and_new_state", () => {
    expect(explain({ result: "ok" }).title).toBe("Done");
    expect(explain({ result: "state", state: "active_overridden" }).title).toBe(
      "Done. The permit is now active under an emergency override.",
    );
    expect(explain({ result: "state", state: "brand_new_state" }).title).toContain("brand new state");
  });

  it("forbidden_names_needed_roles", () => {
    const e = explain(
      { result: "error", error: "Forbidden" },
      { neededRoles: ["permit-approver", "site-admin"] },
    );
    expect(e.title).toBe("Your roles do not allow this.");
    expect(e.details).toContain("Needed role: permit approver or site admin.");
    expect(explain({ result: "error", error: "Forbidden" }, { neededRoles: [] }).details).toContain(
      "No role may take this step.",
    );
    expect(explain({ result: "error", error: "Forbidden" }).details).toContain(
      "Ask a site admin which role this needs.",
    );
  });

  it("blocked_lists_decision_reasons", () => {
    const e = explain({ result: "error", error: "Blocked" }, { decision: red });
    expect(e.details).toEqual([
      "Hot work in this space conflicts with permit P-7.",
      "The plant room is closed.",
    ]);
  });

  it("invalid_transition_names_state", () => {
    const e = explain(
      { result: "error", error: "InvalidTransition" },
      { fromState: "suspended_system", transition: "issue" },
    );
    expect(e.details).toContain("When you signed, the permit was suspended by the system.");
    expect(e.details).toContain("Requested step: issue permit.");
  });

  it("statement_mismatch_asks_to_read_again", () => {
    expect(explain({ result: "error", error: "StatementMismatch" }).title).toBe(
      "The statement changed. Please read it again.",
    );
  });
  it("help_key_is_the_error_name_or_generic", () => {
    expect(explain({ result: "error", error: "TrainingNotCurrent" }).helpKey).toBe("TrainingNotCurrent");
    expect(explain({ result: "error", error: "Zzz" }).helpKey).toBe("generic");
    expect(explain({ result: "ok" }).helpKey).toBeUndefined();
    expect(explain({ result: "state", state: "active" }).helpKey).toBeUndefined();
    expect(explain({ result: "later" } as unknown as Parameters<typeof explain>[0]).helpKey).toBe("generic");
  });
});
