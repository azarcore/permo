import { describe, expect, it } from "vitest";

import { shiftTimes } from "./timeShift";

const DAY = 86_400_000;

describe("shiftTimes", () => {
  it("shifts_rfc3339_times_and_keeps_other_strings", () => {
    const value = {
      at: "2026-11-01T10:00:00Z",
      precise: "2026-11-01T10:00:00.250Z",
      offset: "2026-11-01T12:00:00+02:00",
      id: "GAS-1",
      text: "Valid until 2026-11-01T10:00:00Z, see notes",
      version: "2026-11-01",
      n: 3,
      none: null,
      list: ["2026-11-01T10:00:00Z", "plain"],
    };
    expect(shiftTimes(value, 2 * DAY + 1000)).toEqual({
      at: "2026-11-03T10:00:01Z",
      precise: "2026-11-03T10:00:01.250Z",
      offset: "2026-11-03T10:00:01Z",
      id: "GAS-1",
      text: "Valid until 2026-11-01T10:00:00Z, see notes",
      // A date-only string outside a date field is not a time.
      version: "2026-11-01",
      n: 3,
      none: null,
      list: ["2026-11-03T10:00:01Z", "plain"],
    });
  });

  it("shifts_date_fields_by_whole_days", () => {
    const record = { passed_on: "2026-10-01", expires_on: "2026-10-04", course: "fire-watch" };
    // 30 days and a few hours: dates move by 30 whole days.
    expect(shiftTimes(record, 30 * DAY + 5 * 3_600_000)).toEqual({
      passed_on: "2026-10-31",
      expires_on: "2026-11-03",
      course: "fire-watch",
    });
    expect(shiftTimes({ expires_on: null }, 30 * DAY)).toEqual({ expires_on: null });
  });

  it("date_fields_never_land_ahead_of_their_times", () => {
    // 30 days and 13 hours: dates move 30 whole days (rounding would give 31
    // and put the date ahead of the time recorded with it).
    const shifted = shiftTimes(
      { passed_on: "2026-11-06", recorded_at: "2026-11-06T00:30:00Z" },
      30 * DAY + 13 * 3_600_000,
    ) as { passed_on: string; recorded_at: string };
    expect(shifted.recorded_at).toBe("2026-12-06T13:30:00Z");
    expect(shifted.passed_on).toBe("2026-12-06");
    expect(shifted.passed_on <= shifted.recorded_at.slice(0, 10)).toBe(true);
  });

  it("time_shift_keeps_relative_expiry", () => {
    // Recorded 30 days ago: a pass with an expiry 3 days later, a course that
    // had lapsed at capture, a gas test valid for 4 hours after capture.
    const capturedAt = Date.parse("2026-11-06T09:00:00Z");
    const now = capturedAt + 30 * DAY;
    const recorded = {
      training: [
        { course: "gas-testing", passed_on: "2026-11-05", expires_on: "2026-11-08", state: "current" },
        { course: "fire-watch", passed_on: "2025-11-01", expires_on: "2026-11-01", state: "expired" },
      ],
      gas: { valid_until: "2026-11-06T13:00:00Z" },
    };
    const shifted = shiftTimes(recorded, now - capturedAt) as typeof recorded;
    const [pass, lapsed] = shifted.training as [(typeof recorded.training)[0], (typeof recorded.training)[1]];
    const days = (a: string, b: string) => (Date.parse(b) - Date.parse(a)) / DAY;
    expect(days(pass.passed_on, pass.expires_on)).toBe(3);
    // Still current today, as it was at capture.
    expect(Date.parse(pass.expires_on) + DAY).toBeGreaterThan(now);
    // The lapsed course is still lapsed relative to now.
    expect(Date.parse(lapsed.expires_on) + DAY).toBeLessThan(now);
    // The gas test is still valid for 4 hours from now.
    expect(Date.parse(shifted.gas.valid_until) - now).toBe(4 * 3_600_000);
  });

  it("leaves_the_input_untouched", () => {
    const value = { at: "2026-11-01T10:00:00Z" };
    shiftTimes(value, DAY);
    expect(value.at).toBe("2026-11-01T10:00:00Z");
  });
});
