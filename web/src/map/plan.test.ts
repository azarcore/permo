import { describe, expect, it } from "vitest";

import type { Shape } from "../api/events";
import type { SpaceView } from "../api/queries";
import {
  bounds3,
  datumLabel,
  overlaps,
  planSheets,
  projectShape,
  roomSpaces,
  roomsOverlapping,
  scaleBarMetres,
  zOnSheet,
} from "./plan";
import { box, spaces } from "./planFixture";

describe("projectShape", () => {
  it("projects_box_prism_cylinder_sphere_union", () => {
    expect(projectShape(box(1, 2, 0, 4, 6, 3))).toEqual([{ kind: "rect", x: 1, y: 2, w: 3, h: 4 }]);
    const prism: Shape = { type: "prism", polygon: [[0, 0], [2, 0], [1, 2]], z_min: 0, z_max: 1 };
    expect(projectShape(prism)).toEqual([{ kind: "poly", points: [[0, 0], [2, 0], [1, 2]] }]);
    const cyl: Shape = { type: "cylinder", center: [2, 3], radius: 1, z_min: 0, z_max: 5 };
    expect(projectShape(cyl)).toEqual([{ kind: "circle", cx: 2, cy: 3, r: 1 }]);
    const sphere: Shape = { type: "sphere", center: { x: 5, y: 6, z: 7 }, radius: 2 };
    expect(projectShape(sphere)).toEqual([{ kind: "circle", cx: 5, cy: 6, r: 2 }]);
    const union: Shape = { type: "union", parts: [box(0, 0, 0, 1, 1, 1), cyl] };
    expect(projectShape(union)).toEqual([
      { kind: "rect", x: 0, y: 0, w: 1, h: 1 },
      { kind: "circle", cx: 2, cy: 3, r: 1 },
    ]);
  });

  it("bounds_cover_every_shape", () => {
    expect(bounds3(box(1, 2, 3, 4, 5, 6))).toEqual({ min: [1, 2, 3], max: [4, 5, 6] });
    expect(bounds3({ type: "sphere", center: { x: 5, y: 6, z: 7 }, radius: 2 })).toEqual({
      min: [3, 4, 5],
      max: [7, 8, 9],
    });
    expect(bounds3({ type: "cylinder", center: [2, 3], radius: 1, z_min: 0, z_max: 5 })).toEqual({
      min: [1, 2, 0],
      max: [3, 4, 5],
    });
    expect(
      bounds3({ type: "prism", polygon: [[0, 0], [2, 0], [1, 2]], z_min: 1, z_max: 2 }),
    ).toEqual({ min: [0, 0, 1], max: [2, 2, 2] });
    expect(bounds3({ type: "union", parts: [box(0, 0, 0, 1, 1, 1), box(2, 2, 2, 3, 3, 3)] })).toEqual({
      min: [0, 0, 0],
      max: [3, 3, 3],
    });
  });
});

describe("planSheets", () => {
  it("sheets_top_level_first_with_other_last", () => {
    const sheets = planSheets(spaces);
    expect(sheets.map((s) => s.level?.id ?? "Other")).toEqual(["L3", "L2", "L1", "Other"]);
    const ids = (i: number) => sheets[i]?.rooms.map((r) => r.space.id);
    expect(ids(0)).toEqual(["L3-roof", "L3-riser"]);
    expect(ids(1)).toEqual(["L2-plant", "L2-office", "L2-desk"]);
    expect(ids(2)).toEqual(["L1-plant"]);
    expect(ids(3)).toEqual(["yard"]);
    expect(sheets[1]?.zMin).toBe(4);
    expect(sheets[1]?.zMax).toBe(8);
    expect(sheets[1]?.outline).toEqual([{ kind: "rect", x: 0, y: 0, w: 60, h: 30 }]);
    expect(sheets[3]?.outline).toEqual([]);
  });

  it("children_after_parents", () => {
    // Shuffle so the child is listed before its parent.
    const desk0 = spaces.filter((s) => s.id === "L2-desk");
    const shuffled = [...desk0, ...spaces.filter((s) => s.id !== "L2-desk")];
    const l2 = planSheets(shuffled).find((s) => s.level?.id === "L2");
    const rooms = l2?.rooms ?? [];
    const desk = rooms.find((r) => r.space.id === "L2-desk");
    const office = rooms.find((r) => r.space.id === "L2-office");
    expect(desk && office && desk.depth > office.depth).toBe(true);
    expect(rooms.findIndex((r) => r.space.id === "L2-desk")).toBeGreaterThan(
      rooms.findIndex((r) => r.space.id === "L2-office"),
    );
  });
});

describe("datum", () => {
  it("datum_and_order_come_from_the_level_alone", () => {
    const dip = [...spaces, { ...(spaces[0] as SpaceView), id: "pit", name: "Pit", parent: "L2", level: false, shape: box(0, 0, -2, 1, 1, 5) }];
    const sheets = planSheets(dip);
    expect(sheets.map((s) => s.level?.id ?? "Other")).toEqual(["L3", "L2", "L1", "Other"]);
    const l2 = sheets.find((s) => s.level?.id === "L2");
    expect(l2?.zMin).toBe(4);
    expect(l2?.drawMin).toBe(-2);
  });
});

describe("overlaps", () => {
  it("overlap_is_closed_intervals", () => {
    const a = bounds3(box(0, 0, 0, 1, 1, 1));
    expect(overlaps(a, bounds3(box(1, 0, 0, 2, 1, 1)))).toBe(true);
    expect(overlaps(a, bounds3(box(1.01, 0, 0, 2, 1, 1)))).toBe(false);
    expect(overlaps(a, bounds3(box(0, 0, 1.01, 1, 1, 2)))).toBe(false);
  });

  it("rooms_overlapping_permit_volume", () => {
    const ids = (v: Shape) => roomsOverlapping(v, spaces).map((s) => s.id);
    // The office holds the desk area, so it is a container, not a room.
    expect(ids(box(25, 3, 5, 26, 4, 6))).toEqual(["L2-desk"]);
    expect(ids(box(25, 10, 5, 26, 11, 6))).toEqual([]);
    expect(ids(box(5, 5, 5, 21, 6, 6))).toEqual(["L2-plant"]);
    expect(ids(box(100, 100, 100, 101, 101, 101))).toEqual([]);
  });

  it("rooms_overlapping_ignores_touching_faces", () => {
    const rooms: SpaceView[] = [
      { id: "L1-plant", name: "Level 1 plant room", parent: null, level: false, tags: [], shape: box(0, 0, 0, 10, 10, 4) },
      { id: "L2-plant", name: "Level 2 plant room", parent: null, level: false, tags: [], shape: box(0, 0, 4, 10, 10, 8) },
    ] as SpaceView[];
    expect(roomsOverlapping(box(2, 2, 4, 5, 5, 8), rooms).map((s) => s.id)).toEqual(["L2-plant"]);
    // A flat volume is counted where the closed box holds it.
    expect(roomsOverlapping(box(2, 2, 4, 5, 5, 4), rooms).map((s) => s.id)).toEqual(["L1-plant", "L2-plant"]);
  });

  it("rooms_overlapping_skips_containers", () => {
    const rooms: SpaceView[] = [
      { id: "B", name: "Building", parent: null, level: false, tags: [], shape: box(0, 0, 0, 60, 30, 8) },
      { id: "R", name: "Room", parent: "B", level: false, tags: [], shape: box(0, 0, 0, 10, 10, 4) },
    ] as SpaceView[];
    expect(roomsOverlapping(box(2, 2, 1, 5, 5, 3), rooms).map((s) => s.id)).toEqual(["R"]);
  });
});

describe("scale and datum", () => {
  it("scale_bar_choice", () => {
    expect([3, 12, 40, 200].map(scaleBarMetres)).toEqual([1, 2, 10, 20]);
  });

  it("datum_labels", () => {
    expect(datumLabel(0)).toBe("±0.00 m");
    expect(datumLabel(4.2)).toBe("+4.20 m");
    expect(datumLabel(-3)).toBe("-3.00 m");
  });
});

describe("zOnSheet", () => {
  it("open_for_volumes_closed_for_flat_ones", () => {
    expect(zOnSheet(4, 8, 4, 8)).toBe(true);
    expect(zOnSheet(0, 4, 4, 8)).toBe(false);
    expect(zOnSheet(8, 12, 4, 8)).toBe(false);
    expect(zOnSheet(4, 8, 6, 6)).toBe(true);
    expect(zOnSheet(4, 8, 8, 8)).toBe(true);
  });
});

describe("roomSpaces", () => {
  it("room_spaces_are_on_a_level_not_levels_not_containers", () => {
    // The yard is on no level; the office holds the desk area: neither is a room.
    expect(roomSpaces(spaces).map((s) => s.id)).toEqual(["L1-plant", "L2-plant", "L2-desk", "L3-roof", "L3-riser"]);
    expect(roomSpaces([])).toEqual([]);
  });
});
