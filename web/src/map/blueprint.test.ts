import { describe, expect, it } from "vitest";

import type { Shape } from "../api/events";
import { columnLines, dimensionLines, footprintOf, metres, screenAngle } from "./blueprint";

const box = (x0: number, y0: number, x1: number, y1: number): Shape => ({
  type: "box",
  min: { x: x0, y: y0, z: 0 },
  max: { x: x1, y: y1, z: 3 },
});

describe("blueprint helpers", () => {
  it("metres_one_decimal", () => {
    expect(metres(24)).toBe("24.0 m");
    expect(metres(7.26)).toBe("7.3 m");
  });

  it("dimensions_use_bounding_box", () => {
    // An L: two boxes, the bounding box is 24 x 14.
    const fp = footprintOf([box(0, 0, 24, 6), box(0, 6, 8, 14)]);
    expect(fp).toEqual({ minX: 0, minY: 0, maxX: 24, maxY: 14 });
    if (fp === null) throw new Error("no footprint");
    const lines = dimensionLines(fp, 2);
    expect(lines).toEqual([
      { from: [0, 0, 2], to: [24, 0, 2], label: "24.0 m" },
      { from: [24, 0, 2], to: [24, 14, 2], label: "14.0 m" },
    ]);
    expect(footprintOf([])).toBeNull();
  });

  it("column_lines_need_two_levels", () => {
    const fp = { minX: 0, minY: 0, maxX: 10, maxY: 5 };
    expect(columnLines(fp, 0, 9, 1)).toEqual([]);
    const lines = columnLines(fp, 0, 9, 3);
    expect(lines).toHaveLength(4);
    expect(lines[0]).toEqual({ from: [0, 0, 0], to: [0, 0, 9] });
  });

  it("north_angle_follows_projection", () => {
    const o = { x: 100, y: 100 };
    expect(screenAngle(o, { x: 100, y: 50 })).toBeCloseTo(0);
    expect(screenAngle(o, { x: 150, y: 100 })).toBeCloseTo(90);
    expect(screenAngle(o, { x: 100, y: 150 })).toBeCloseTo(180);
    expect(screenAngle(o, { x: 50, y: 100 })).toBeCloseTo(270);
  });
});
