import { describe, expect, it } from "vitest";

import type { GasDefView, GasView } from "../api/queries";
import {
  evidenceMissing,
  evidenceOutside,
  outOfLimit,
  parseReading,
  passExpired,
  safeRange,
  unsafeGases,
  unsafeSpaces,
} from "./model";

const o2: GasDefView = {
  id: "o2",
  name: "Oxygen",
  unit: "% vol",
  low: { value: "19.5", inclusive: true },
  high: { value: "23.5", inclusive: true },
};
const lel: GasDefView = { id: "lel", name: "Flammable gas", unit: "% LEL", low: null, high: { value: "10", inclusive: false } };

const r = (text: string) => {
  const v = parseReading(text);
  if (v === null) throw new Error(`unparseable ${text}`);
  return v;
};

describe("gas model", () => {
  it("parse_reading_accepts_what_the_server_accepts", () => {
    expect(parseReading("19.5")).toBe(19500n);
    expect(parseReading("0")).toBe(0n);
    expect(parseReading("14.25")).toBe(14250n);
    expect(parseReading(" 7 ")).toBe(7000n);
    for (const bad of ["", "-1", "1e3", "1.2345", "NaN", "inf", "abc", ".5", "5.", "1,5", "9223372036854776"]) {
      expect(parseReading(bad)).toBeNull();
    }
  });

  it("limits_at_boundaries", () => {
    expect(outOfLimit(o2, r("19.5"))).toBe(false);
    expect(outOfLimit(o2, r("23.5"))).toBe(false);
    expect(outOfLimit(o2, r("19.499"))).toBe(true);
    expect(outOfLimit(o2, r("23.501"))).toBe(true);
    expect(outOfLimit(lel, r("10"))).toBe(true);
    expect(outOfLimit(lel, r("9.999"))).toBe(false);
  });

  it("safe_range_in_words", () => {
    expect(safeRange(lel)).toBe("below 10 % LEL");
    expect(safeRange(o2)).toBe("at least 19.5 and at most 23.5 % vol");
  });

  it("unsafe_gases_come_from_failed_tests_and_reports", () => {
    const view = {
      gases: [o2, lel],
      spaces: [
        { space: "a", state: "unsafe", sources: ["GT-1", "GR-1", "GT-2"], tags: [] },
        { space: "b", state: "clear", sources: [], tags: [] },
      ],
      tests: [
        { id: "GT-1", readings: { lel: "14" }, outcome: { result: "fail", failed: ["lel"] } },
        // Incomplete, with a failing oxygen reading: that gas counts.
        { id: "GT-2", readings: { o2: "18" }, outcome: { result: "incomplete", missing: ["lel"] } },
      ],
      reports: [{ id: "GR-1", gases: ["lel"] }],
    } as unknown as GasView;
    expect(unsafeGases(view, view.spaces[0] as GasView["spaces"][number])).toEqual(["lel", "o2"]);
    expect([...unsafeSpaces(view)]).toEqual(["a"]);
  });

  it("evidence_missing_never_counts_unknown_as_covered", () => {
    const permit = {
      controls: [
        { kind: "gas-test", evidence: { covered: [], missing: ["b", "a"], outside: false } },
        { kind: "fire-watch", evidence: null },
      ],
    } as unknown as Parameters<typeof evidenceMissing>[0];
    expect(evidenceMissing(permit, Date.parse("2026-11-23T10:00:00Z"))).toEqual(["a", "b"]);
    expect(evidenceOutside(permit)).toBe(false);
  });

  it("evidence_run_out_by_the_client_clock_is_missing", () => {
    const until = "2026-11-23T10:00:00Z";
    const permit = {
      controls: [{ kind: "gas-test", evidence: { covered: [{ space: "c", test: "GT-1", until }], missing: ["a"], outside: true } }],
    } as unknown as Parameters<typeof evidenceMissing>[0];
    expect(evidenceMissing(permit, Date.parse(until) - 1)).toEqual(["a"]);
    // A pass whose until equals now is no longer evidence.
    expect(evidenceMissing(permit, Date.parse(until))).toEqual(["a", "c"]);
    expect(evidenceOutside(permit)).toBe(true);
    expect(passExpired(null, 0)).toBe(false);
    expect(passExpired("not a time", 0)).toBe(true);
  });
});
