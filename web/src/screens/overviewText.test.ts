import { describe, expect, it } from "vitest";

import type { Verdict } from "../api/queries";
import { avatarColour, AVATAR_PALETTE, heroDate, initials, mapSummary, overviewHeadline } from "./overviewText";

describe("overview text", () => {
  it("headline_counts", () => {
    expect(overviewHeadline(null)).toBe("Loading…");
    expect(overviewHeadline(0)).toBe("Nothing is waiting on you.");
    expect(overviewHeadline(1)).toBe("One permit is waiting for your approval.");
    expect(overviewHeadline(2)).toBe("Two permits are waiting for your approval.");
    expect(overviewHeadline(9)).toBe("Nine permits are waiting for your approval.");
    expect(overviewHeadline(12)).toBe("12 permits are waiting for your approval.");
  });

  it("map_summary_not_current", () => {
    const verdicts = new Map<string, Verdict>([["a", "green"]]);
    // Not current: never a count, whatever the last verdicts were.
    expect(mapSummary("Hot work", verdicts, ["a"], false)).toBe("The map is not current.");
    // No verdicts yet (still loading): not current either.
    expect(mapSummary("Hot work", new Map(), ["a"], true)).toBe("The map is not current.");
  });

  it("map_summary_counts_green_and_conditional", () => {
    const verdicts = new Map<string, Verdict>([
      ["a", "green"],
      ["b", "conditional"],
      ["c", "red"],
      // A level's verdict is not one of the spaces counted.
      ["L1", "green"],
      // A verdict this client does not know is not counted as allowed.
      ["d", "maybe" as Verdict],
    ]);
    expect(mapSummary("Hot work", verdicts, ["a", "b", "c", "d", "e"], true)).toBe(
      "Right now, hot work is allowed in 2 of 5 spaces.",
    );
    // An acronym keeps its capitals.
    expect(mapSummary("LPG work", verdicts, ["a"], true)).toBe("Right now, LPG work is allowed in 1 of 1 space.");
  });

  it("hero_date_and_avatars", () => {
    expect(heroDate(new Date(2026, 10, 23, 9))).toBe("Monday, 23 November");
    expect(initials("Ana Reyes")).toBe("AR");
    expect(initials("Olga")).toBe("OL");
    expect(initials("Mary Ann de Vries")).toBe("MV");
    expect(initials("")).toBe("?");
    // Stable per actor, always from the palette.
    expect(avatarColour("actor-1")).toBe(avatarColour("actor-1"));
    for (const id of ["a", "b", "actor-1", "0f3c9a7e-55aa-4b1e-9d1c-123456789abc"])
      expect(AVATAR_PALETTE).toContain(avatarColour(id));
    expect(new Set(["a", "b", "c", "d", "e", "f", "g", "h"].map(avatarColour)).size).toBeGreaterThan(1);
  });
});
