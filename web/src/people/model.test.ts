import { describe, expect, it } from "vitest";

import type { PersonView, TrainingView } from "../api/queries";
import { courseMid, courseStanding, dateLong, defaultExpiry, refusalLines, stateAt } from "./model";

function record(extra: Partial<TrainingView> = {}): TrainingView {
  return {
    id: "TR-1",
    course: "gas-testing",
    passed_on: "2023-12-07",
    expires_on: "2026-12-06",
    state: "current",
    certificate: null,
    recorded_by: "u-cara",
    recorded_at: "2023-12-07T09:00:00Z",
    withdrawn: null,
    ...extra,
  };
}

const at = (iso: string) => Date.parse(iso);

describe("people model", () => {
  it("current_through_its_last_day_by_the_client_clock", () => {
    const r = record({ state: "expiring" });
    expect(stateAt(r, at("2026-12-06T23:59:59Z"))).toBe("expiring");
    expect(stateAt(r, at("2026-12-07T00:00:00Z"))).toBe("expired");
    // More than 30 days ahead: current; 30 days or fewer: expiring.
    expect(stateAt(record(), at("2026-11-05T12:00:00Z"))).toBe("current");
    expect(stateAt(record(), at("2026-11-06T12:00:00Z"))).toBe("expiring");
  });

  it("never_better_than_the_server_said", () => {
    // The client clock behind the server's: the server's worse state stands.
    expect(stateAt(record({ state: "expired" }), at("2026-01-01T00:00:00Z"))).toBe("expired");
    expect(stateAt(record({ state: "withdrawn" }), at("2026-01-01T00:00:00Z"))).toBe("withdrawn");
    // A state this client does not know, or an unreadable day: never current.
    expect(stateAt(record({ state: "lapsed" as never }), at("2026-01-01T00:00:00Z"))).toBe("expired");
    expect(stateAt(record({ expires_on: "soon" }), at("2026-01-01T00:00:00Z"))).toBe("expired");
  });

  it("default_expiry_is_the_pass_day_plus_months_less_a_day", () => {
    expect(defaultExpiry("2026-12-07", 36)).toBe("2029-12-06");
    // A day past the end of the shorter month clamps to its last day first.
    expect(defaultExpiry("2026-01-31", 1)).toBe("2026-02-27");
    expect(defaultExpiry("2024-02-29", 12)).toBe("2025-02-27");
    expect(defaultExpiry("2024-03-01", 24)).toBe("2026-02-28");
    expect(defaultExpiry("2026-12-07", null)).toBeNull();
    expect(defaultExpiry("", 36)).toBeNull();
  });

  it("renewal_and_withdrawal_overlap", () => {
    const now = at("2026-06-01T12:00:00Z");
    const old = record({ id: "TR-1", expires_on: "2025-01-01", state: "expired" });
    const renewed = record({ id: "TR-2", expires_on: "2029-01-01" });
    const person: PersonView = { actor: "u-gary", name: "Gary", roles: [], training: [old, renewed] };
    expect(courseStanding(person, "gas-testing", now)).toMatchObject({ state: "current", record: { id: "TR-2" } });
    const withdrawn = { ...renewed, state: "withdrawn" as const, withdrawn: { by: "u-cara", at: "2026-05-02T08:00:00Z" } };
    expect(courseStanding({ ...person, training: [old, withdrawn] }, "gas-testing", now)).toMatchObject({
      state: "withdrawn",
      record: { id: "TR-2" },
    });
    expect(courseStanding(person, "hot-work", now)).toEqual({ state: "missing" });
  });

  it("refusal_lines_name_each_course", () => {
    const now = at("2026-06-01T12:00:00Z");
    const view = {
      courses: [
        { id: "gas-testing", name: "Gas testing", valid_for_months: 36 },
        { id: "fire-watch", name: "Fire watch", valid_for_months: 36 },
      ],
      people: [
        {
          actor: "u-gary",
          name: "Gary",
          roles: [],
          training: [record({ expires_on: "2026-03-03", state: "expired" as const })],
        },
      ],
    };
    const refusal = { error: "TrainingNotCurrent", role: "gas-tester", courses: ["fire-watch", "gas-testing"] };
    expect(refusalLines(refusal, view, "u-gary", now)).toEqual([
      "You have no fire watch training on record",
      "Your gas testing training expired on 3 March 2026",
      "Needed for the gas tester role.",
    ]);
    // No people view (loading or failed): the courses alone.
    expect(refusalLines(refusal, undefined, "u-gary", now)).toEqual([
      "Your fire-watch training is not current",
      "Your gas-testing training is not current",
      "Needed for the gas tester role.",
    ]);
    expect(refusalLines({ error: "HolderTrainingNotCurrent", courses: ["fire-watch"] }, view, "u-gary", now)).toEqual([
      "The permit holder has no current fire watch training",
    ]);
  });

  it("dates_and_names_in_words", () => {
    expect(dateLong("2026-03-03")).toBe("3 March 2026");
    expect(dateLong("not a day")).toBe("not a day");
    expect(courseMid("Gas testing")).toBe("gas testing");
    expect(courseMid("CO detection")).toBe("CO detection");
  });
});
