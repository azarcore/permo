import { describe, expect, it } from "vitest";

import { isoLevels, SLAB_THICKNESS } from "./iso";
import { spaces } from "./planFixture";

/** The element at `i` (a test fails loudly when it is missing). */
function at<T>(list: readonly T[], i: number): T {
  const v = list[i];
  if (v === undefined) throw new Error(`nothing at ${i}`);
  return v;
}

const pairs = (points: string) => points.trim().split(/\s+/).map((p) => p.split(",").map(Number));

describe("isoLevels", () => {
  it("iso_levels_top_first_with_rooms", () => {
    const { levels, viewBox } = isoLevels(spaces, { width: 300 });
    // Levels only (the space on no level is not drawn), the highest first.
    expect(levels.map((l) => l.level.id)).toEqual(["L3", "L2", "L1"]);
    // Pulled apart: each level lower on the drawing than the one above it.
    expect(at(levels, 0).y).toBeLessThan(at(levels, 1).y);
    expect(at(levels, 1).y).toBeLessThan(at(levels, 2).y);
    // Rooms (not containers: the office holds the desk area).
    expect(at(levels, 1).rooms.map((r) => r.space.id)).toEqual(["L2-plant", "L2-desk"]);
    // A box room is a four-cornered diamond: x' = (x - y)·k, y' = (x + y)·k/2 + offset.
    const plant = pairs(at(at(levels, 1).rooms, 0).points);
    expect(plant).toHaveLength(4);
    const [x0 = NaN, y0 = NaN] = at(plant, 0); // model (0, 0)
    const [x1 = NaN, y1 = NaN] = at(plant, 1); // model (10, 0)
    const k = (x1 - x0) / 10;
    expect(k).toBeGreaterThan(0);
    expect(y1 - y0).toBeCloseTo((10 * k) / 2);
    expect(y0).toBeCloseTo(at(levels, 1).y);

    // The view box holds every point and is `width` wide.
    const [vx = NaN, vy = NaN, vw = NaN, vh = NaN] = viewBox.split(" ").map(Number);
    expect(vw).toBeCloseTo(300);
    for (const l of levels)
      for (const [x, y] of [...pairs(l.slab), ...l.rooms.flatMap((r) => pairs(r.points))]) {
        expect(x).toBeGreaterThanOrEqual(vx);
        expect(x).toBeLessThanOrEqual(vx + vw);
        expect(y).toBeGreaterThanOrEqual(vy);
        expect(y).toBeLessThanOrEqual(vy + vh);
      }
  });

  it("iso_levels_do_not_cover_the_level_below", () => {
    // Each slab (with its edge) ends above the next level's slab starts, so
    // no level hides the rooms of the one below.
    const { levels } = isoLevels(spaces, { width: 300 });
    const ys = (points: string) => pairs(points).map(([, y]) => y ?? NaN);
    for (let i = 0; i + 1 < levels.length; i++) {
      const upper = Math.max(...ys(at(levels, i).slab)) + SLAB_THICKNESS;
      const lower = Math.min(...ys(at(levels, i + 1).slab));
      expect(upper, `${at(levels, i).level.id} over ${at(levels, i + 1).level.id}`).toBeLessThanOrEqual(lower);
    }
  });

  it("iso_levels_empty_model", () => {
    const { levels, viewBox } = isoLevels([]);
    expect(levels).toEqual([]);
    expect(viewBox.split(" ")).toHaveLength(4);
  });
});
