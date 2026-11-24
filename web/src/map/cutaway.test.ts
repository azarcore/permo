import { describe, expect, it } from "vitest";

import type { Shape } from "../api/events";
import {
  cutawayLayout,
  centredLabelShown,
  centredLabelX,
  labelAnchor,
  labelPoint,
  slabCorners,
  toThree,
  levelGap,
  explodedOffsets,
  footprint,
  LEVEL_GAP_M,
  offsetForVolume,
  sheetForVolume,
} from "./cutaway";
import { bounds3, planSheets } from "./plan";
import { box, spaces } from "./planFixture";

describe("explodedOffsets", () => {
  // The fixture with its levels shrunk to a 10 m square: the gap stays at the minimum.
  const small = spaces.map((s) =>
    s.level ? { ...s, shape: { ...s.shape, max: { ...(s.shape as { max: object }).max, x: 10, y: 10 } } } : s,
  ) as typeof spaces;

  it("offsets_stack_from_bottom", () => {
    expect(LEVEL_GAP_M).toBe(3);
    const sheets = planSheets(small);
    expect(levelGap(sheets)).toBe(3);
    const offsets = explodedOffsets(sheets);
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

  it("gap_scales_with_footprint", () => {
    // 60 x 30 m levels: 0.3 x 60 = 18 m.
    const sheets = planSheets(spaces);
    expect(levelGap(sheets)).toBe(18);
    const offsets = explodedOffsets(sheets);
    expect([offsets.get("L1"), offsets.get("L2"), offsets.get("L3")]).toEqual([0, 18, 36]);
    expect(offsets.get("L2-office")).toBe(18);
    // No levels: the minimum.
    expect(levelGap(planSheets(spaces.filter((s) => !s.level && s.parent === null)))).toBe(3);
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
    expect(offsetForVolume(box(1, 1, 5, 3, 3, 7), sheets, offsets)).toBe(18);
    // Across L2 and L3: the lowest.
    expect(offsetForVolume(box(1, 1, 6, 3, 3, 10), sheets, offsets)).toBe(18);
    // Touching L2's ceiling only is L3 (open-interval overlap, as the plans).
    expect(offsetForVolume(box(1, 1, 8, 3, 3, 9), sheets, offsets)).toBe(36);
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

describe("cutawayLayout", () => {
  const building = {
    id: "building",
    name: "Building",
    parent: null,
    level: false,
    tags: [],
    shape: box(0, 0, 0, 60, 30, 12),
  } as unknown as (typeof spaces)[number];
  const withBuilding = [...spaces, building];

  it("layout_applies_offsets_to_slabs_and_rooms", () => {
    const layout = cutawayLayout(withBuilding, null);
    const slab = (id: string) => layout.slabs.find((s) => s.id === id);
    expect(slab("L1")?.dz).toBe(0);
    expect(slab("L2")?.dz).toBe(18);
    expect(slab("L3")?.dz).toBe(36);
    // The slab sits under the level's floor, 0.15 m thick.
    expect(bounds3(slab("L2")?.shape ?? box(0, 0, 0, 0, 0, 0))).toEqual({ min: [0, 0, 3.85], max: [60, 30, 4] });
    const room = (id: string) => layout.rooms.find((r) => r.space.id === id);
    expect(room("L1-plant")?.dz).toBe(0);
    expect(room("L2-plant")?.dz).toBe(18);
    expect(room("L3-roof")?.dz).toBe(36);
    expect(room("yard")?.dz).toBe(0);
  });

  it("only_spaces_that_hold_others_are_edges_only", () => {
    const layout = cutawayLayout(withBuilding, null);
    const edgesOnly = (id: string) => layout.rooms.find((r) => r.space.id === id)?.edgesOnly;
    expect(edgesOnly("L2-office")).toBe(true); // holds the desk area
    expect(edgesOnly("L2-desk")).toBe(false);
    expect(edgesOnly("L2-plant")).toBe(false);
    expect(edgesOnly("yard")).toBe(false); // on no level, within one level's height
  });

  it("spanning_other_spaces_not_drawn", () => {
    // On no level and across several levels: it would wrap the unexploded floors.
    const ids = cutawayLayout(withBuilding, null).rooms.map((r) => r.space.id);
    expect(ids).not.toContain("building");
    expect(ids).toContain("yard");
  });

  it("label_anchor_is_its_own_slab_top", () => {
    const layout = cutawayLayout(withBuilding, null);
    const sheets = planSheets(withBuilding);
    for (const slab of layout.slabs) {
      const sheet = sheets.find((s) => s.level?.id === slab.id);
      if (sheet === undefined) throw new Error("no sheet");
      const corners = slabCorners(sheet, layout.offsets);
      expect(corners).toEqual(slab.corners);
      // At the top of its own lifted slab, not any other level's.
      const top = bounds3(slab.shape).max[2] + slab.dz;
      for (const c of corners) expect(c[2]).toBe(top);
    }
    const z = (id: string) => layout.slabs.find((s) => s.id === id)?.corners[0]?.[2];
    expect([z("L1"), z("L2"), z("L3")]).toEqual([0, 22, 44]);
    // Server (x, y, z), z up → three (x, z, -y), y up.
    expect(toThree([1, 2, 3])).toEqual([1, 3, -2]);
  });

  it("labels_only_for_levels_at_their_own_slab_corners", () => {
    const layout = cutawayLayout(withBuilding, null);
    expect(layout.slabs.map((s) => s.name)).toEqual(["Level 3", "Level 2", "Level 1"]);
    const l2 = layout.slabs.find((s) => s.id === "L2");
    expect(l2?.datum).toBe("+4.00 m");
    // The four plan corners of the level, at its lifted floor height.
    expect(l2?.corners).toEqual([
      [0, 0, 22],
      [60, 0, 22],
      [60, 30, 22],
      [0, 30, 22],
    ]);
    const heights = layout.slabs.map((s) => s.corners[0]?.[2]);
    expect(new Set(heights).size).toBe(3);
  });

  it("level_filter_keeps_one_slab_and_its_rooms", () => {
    const layout = cutawayLayout(withBuilding, "L2");
    expect(layout.slabs.map((s) => s.id)).toEqual(["L2"]);
    expect(layout.rooms.map((r) => r.space.id).sort()).toEqual(["L2-desk", "L2-office", "L2-plant"]);
  });
});

describe("labelPoint", () => {
  it("label_point_is_leftmost_visible_corner_in_canvas_pixels", () => {
    // Normalised device coordinates: x, y in -1..1 (y up), z in -1..1 when visible.
    const p = labelPoint(
      [
        { x: 0.5, y: 0, z: 0.5 },
        { x: -0.5, y: 0.5, z: 0.5 },
        { x: -0.9, y: 0, z: 1.5 }, // beyond the far plane: ignored
      ],
      800,
      400,
    );
    expect(p).toEqual({ x: 200, y: 100 });
    expect(labelPoint([{ x: 0, y: 0, z: 2 }], 800, 400)).toBeNull();
    expect(labelPoint([{ x: -1, y: -1, z: 0 }], 800, 400)).toEqual({ x: 0, y: 400 });
  });
});

describe("labelAnchor", () => {
  it("label_anchor_stays_inside_canvas", () => {
    // Fits: the right edge sits at the point.
    expect(labelAnchor({ x: 300, y: 40 }, 100)).toEqual({ x: 300, y: 40 });
    // Would start under the 8 px pad: pushed right.
    expect(labelAnchor({ x: 50, y: 40 }, 100)).toEqual({ x: 108, y: 40 });
    expect(labelAnchor({ x: 20, y: 5 }, 60, 12)).toEqual({ x: 72, y: 5 });
    // With a frame: y stays inside the canvas (label 40 px tall, 8 px pad).
    const frame = { height: 300, labelHeight: 40 };
    expect(labelAnchor({ x: 300, y: 2 }, 100, 8, frame)).toEqual({ x: 300, y: 28 });
    expect(labelAnchor({ x: 300, y: 299 }, 100, 8, frame)).toEqual({ x: 300, y: 272 });
    // And clear of a box in the top-left (north arrow, 60 x 70): pushed below it.
    const avoid = { ...frame, avoid: { w: 60, h: 70 } };
    expect(labelAnchor({ x: 90, y: 40 }, 80, 8, avoid)).toEqual({ x: 90, y: 90 });
    // Not overlapping horizontally: left alone.
    expect(labelAnchor({ x: 300, y: 40 }, 80, 8, avoid)).toEqual({ x: 300, y: 40 });
  });
});

describe("centredLabelX", () => {
  it("centred_label_stays_inside_canvas", () => {
    // Fits: centred on the point.
    expect(centredLabelX(200, 60, 400)).toBe(200);
    // Near the right edge: right edge of the label at width - pad.
    expect(centredLabelX(390, 60, 400)).toBe(362);
    // Near the left edge: left edge of the label at pad.
    expect(centredLabelX(5, 60, 400)).toBe(38);
    // Wider than the canvas: centred.
    expect(centredLabelX(10, 500, 400)).toBe(200);
  });
});

describe("centredLabelShown", () => {
  it("centred_label_hidden_when_its_point_is_far_outside", () => {
    expect(centredLabelShown(200, 60, 400)).toBe(true);
    expect(centredLabelShown(-20, 60, 400)).toBe(true); // within half a width outside
    expect(centredLabelShown(-31, 60, 400)).toBe(false);
    expect(centredLabelShown(431, 60, 400)).toBe(false);
  });
});
