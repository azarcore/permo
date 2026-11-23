import { describe, expect, it } from "vitest";
import { whenShort } from "./format";

describe("whenShort", () => {
  it("whenShort_today_and_other_day", () => {
    const now = new Date(2026, 10, 23, 10, 0);
    expect(whenShort("2026-11-23T02:42", now)).toBe("Today 02:42");
    expect(whenShort("2026-11-21T18:05", now)).toBe("21 Nov 18:05");
    expect(whenShort("not a time", now)).toBe("not a time");
  });

  it("whenShort_adds_the_year_when_not_this_year", () => {
    const now = new Date(2026, 10, 23, 10, 0);
    expect(whenShort("2025-11-21T18:05", now)).toBe("21 Nov 2025 18:05");
    expect(whenShort("2026-01-02T07:00", now)).toBe("2 Jan 07:00");
    expect(whenShort("2027-01-02T07:00", now)).toBe("2 Jan 2027 07:00");
  });
});
