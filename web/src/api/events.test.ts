import { describe, expect, it } from "vitest";

import { isEventOf } from "./events";

describe("event guards", () => {
  it("is_event_of_checks_kind_and_core_fields", () => {
    const ticked = {
      kind: "ticked",
      now: "2026-11-23T10:00:00Z",
      changed: ["p1"],
      outcome: { result: "ok" },
      rechecks: [],
    };
    expect(isEventOf("ticked", ticked)).toBe(true);
    expect(isEventOf("permit_created", ticked)).toBe(false);
    expect(isEventOf("ticked", { kind: "ticked" })).toBe(false);
    expect(isEventOf("ticked", null)).toBe(false);
    expect(isEventOf("site_created", { kind: "site_created", site: "s1" })).toBe(true);
  });

  it("recognises_engine_upgraded", () => {
    const upgraded = {
      kind: "engine_upgraded",
      from: "0.2.0",
      to: "0.3.0",
      now: "2026-11-23T10:00:00Z",
      rechecks: [],
    };
    expect(isEventOf("engine_upgraded", upgraded)).toBe(true);
    expect(isEventOf("ticked", upgraded)).toBe(false);
  });
});
