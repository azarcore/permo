import { describe, expect, it } from "vitest";

import type { Shape } from "../api/events";
import {
  explodedOffsets,
  footprint,
  LEVEL_GAP_M,
  offsetForVolume,
  sheetForVolume,
} from "./cutaway";
import { bounds3, planSheets } from "./plan";
import { box, spaces } from "./planFixture";

describe("explodedOffsets", () => {
  it("offsets_stack_from_bottom", () => {
    expect(LEVEL_GAP_M).toBe(3);
    const offsets = explodedOffsets(planSheets(spaces));
    expect(offsets.get("L1")).toBe(0);
    expect(offsets.get("L2")).toBe(3);
    expect(offsets.get("L3")).toBe(6);
    expect(offsets.get("L1-plant")).toBe(0);
    expect(offsets.get("L2-plant")).toBe(3);
    expect(offsets.get("L2-office")).toBe(3);
    expect(offsets.get("L2-desk")).toBe(3);
    expect(offsets.get("L3-roof")).toBe(6);
    expect(offsets.get("L3-riser")).toBe(6);
  });

  it("offsets_do_not_depend_on_sheet_order", () => {
    const sheets = planSheets(spaces);
    const reversed = explodedOffsets([...sheets].reverse());
    expect(reversed).toEqual(explodedOffsets(sheets));
  });

  it("other_spaces_not_offset", () => {
    const offsets = explodedOffsets(planSheets(spaces));
    expect(offsets.get("yard") ?? 0).toBe(0);
  });
});

describe("offsetForVolume", () => {
  const sheets = planSheets(spaces);
  const offsets = explodedOffsets(sheets);

  it("permit_offset_follows_its_level", () => {
    // Inside L2 (z 4..8).
    expect(offsetForVolume(box(1, 1, 5, 3, 3, 7), sheets, offsets)).toBe(3);
    // Across L2 and L3: the lowest.
    expect(offsetForVolume(box(1, 1, 6, 3, 3, 10), sheets, offsets)).toBe(3);
    // Touching L2's ceiling only is L3 (open-interval overlap, as the plans).
    expect(offsetForVolume(box(1, 1, 8, 3, 3, 9), sheets, offsets)).toBe(6);
    // On no level.
    expect(offsetForVolume(box(1, 1, 20, 3, 3, 22), sheets, offsets)).toBe(0);
  });

  it("volume_sheet_is_the_lowest_level_it_overlaps", () => {
    expect(sheetForVolume(box(1, 1, 2, 3, 3, 10), sheets)?.level?.id).toBe("L1");
    expect(sheetForVolume(box(1, 1, 30, 3, 3, 31), sheets)).toBeNull();
  });
});

describe("footprint", () => {
  it("footprint_keeps_plan_and_replaces_height", () => {
    const sphere: Shape = { type: "sphere", center: { x: 5, y: 6, z: 7 }, radius: 2 };
    const prism: Shape = { type: "prism", polygon: [[0, 0], [2, 0], [1, 2]], z_min: 3, z_max: 9 };
    const union: Shape = { type: "union", parts: [box(0, 0, 0, 1, 1, 4), sphere, prism] };
    const slab = footprint(union, -0.15, 0);
    expect(bounds3(slab)).toEqual({ min: [0, 0, -0.15], max: [7, 8, 0] });
    expect(bounds3(footprint(box(1, 2, 3, 4, 5, 6), 3, 3.05))).toEqual({ min: [1, 2, 3], max: [4, 5, 3.05] });
    expect(footprint(sphere, 1, 2)).toEqual({ type: "cylinder", center: [5, 6], radius: 2, z_min: 1, z_max: 2 });
  });
});
