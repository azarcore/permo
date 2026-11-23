import { describe, expect, it } from "vitest";

import type { Verdict } from "../api/queries";
import { avatarColour, AVATAR_PALETTE, heroDate, initials, mapSummary, overviewHeadline } from "./overviewText";

describe("overview text", () => {
  it("headline_counts", () => {
    expect(overviewHeadline(null)).toBe("Loading…");
    expect(overviewHeadline(0)).toBe("Nothing is waiting on you.");
    expect(overviewHeadline(1)).toBe("One permit is waiting on you.");
    expect(overviewHeadline(2)).toBe("Two permits are waiting on you.");
    expect(overviewHeadline(9)).toBe("Nine permits are waiting on you.");
    expect(overviewHeadline(12)).toBe("12 permits are waiting on you.");
  });

  it("map_summary_not_current", () => {
    const verdicts = new Map<string, Verdict>([["a", "green"]]);
    // Not current: never a count, whatever the last verdicts were.
    expect(mapSummary("Hot work", verdicts, ["a"], false)).toBe("The map is not current.");
    // No verdicts yet (still loading): not current either.
    expect(mapSummary("Hot work", new Map(), ["a"], true)).toBe("The map is not current.");
    // No rooms (the model not loaded): never "0 of 0".
    expect(mapSummary("Hot work", verdicts, [], true)).toBe("The map is not current.");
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

  it("avatar_palette_is_dark_enough_for_white_initials", () => {
    expect(AVATAR_PALETTE).toEqual(["#7C3AED", "#0369A1", "#4F46E5", "#A21CAF", "#475569"]);
    const lum = (hex: string) => {
      const [r, g, b] = [1, 3, 5].map((i) => {
        const c = parseInt(hex.slice(i, i + 2), 16) / 255;
        return c <= 0.03928 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4;
      });
      return 0.2126 * (r ?? 0) + 0.7152 * (g ?? 0) + 0.0722 * (b ?? 0);
    };
    for (const hex of AVATAR_PALETTE) expect((1 + 0.05) / (lum(hex) + 0.05), hex).toBeGreaterThanOrEqual(4.5);
  });

  it("hero_date_and_avatars", () => {
    expect(heroDate(new Date(2026, 10, 23, 9))).toBe("Monday, 23 November");
    expect(initials("Ana Reyes")).toBe("AR");
    expect(initials("Olga")).toBe("O");
    // Letters only: brackets and other marks are not initials.
    expect(initials("Alice (requester)")).toBe("AR");
    expect(initials("Bob (area authority)")).toBe("BA");
    expect(initials("(admin) Carla")).toBe("AC");
    expect(initials("Mary Ann de Vries")).toBe("MA");
    expect(initials("")).toBe("?");
    expect(initials("42 (#)")).toBe("?");
    // Stable per actor, always from the palette.
    expect(avatarColour("actor-1")).toBe(avatarColour("actor-1"));
    for (const id of ["a", "b", "actor-1", "0f3c9a7e-55aa-4b1e-9d1c-123456789abc"])
      expect(AVATAR_PALETTE).toContain(avatarColour(id));
    expect(new Set(["a", "b", "c", "d", "e", "f", "g", "h"].map(avatarColour)).size).toBeGreaterThan(1);
  });
});
