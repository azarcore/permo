import { Box3, Vector3, type BufferGeometry } from "three";
import { describe, expect, it } from "vitest";

import type { Shape } from "../api/events";
import { applyWorldUVs, boundsOf, shapeToGeometry, VERDICT_STYLES } from "./shapes";

function bounds(geoms: BufferGeometry[]): Box3 {
  return boundsOf(geoms);
}

function expectBox(b: Box3, min: [number, number, number], max: [number, number, number]) {
  const near = (a: Vector3, e: [number, number, number]) => {
    expect(a.x).toBeCloseTo(e[0], 5);
    expect(a.y).toBeCloseTo(e[1], 5);
    expect(a.z).toBeCloseTo(e[2], 5);
  };
  near(b.min, min);
  near(b.max, max);
}

describe("shapeToGeometry", () => {
  it("renders_every_shape_variant", () => {
    // Server (x, y, z) with z up maps to three (x, z, -y) with y up.
    const box: Shape = { type: "box", min: { x: 0, y: 0, z: 0 }, max: { x: 60, y: 30, z: 12 } };
    const prism: Shape = {
      type: "prism",
      polygon: [
        [0, 0],
        [10, 0],
        [10, 5],
        [0, 5],
      ],
      z_min: 2,
      z_max: 6,
    };
    const cylinder: Shape = { type: "cylinder", center: [50, 25], radius: 3, z_min: 8, z_max: 12 };
    const sphere: Shape = { type: "sphere", center: { x: 1, y: 2, z: 3 }, radius: 1 };
    const union: Shape = { type: "union", parts: [box, { type: "union", parts: [sphere, prism] }] };

    const cases: [Shape, number, [number, number, number], [number, number, number]][] = [
      [box, 1, [0, 0, -30], [60, 12, 0]],
      [prism, 1, [0, 2, -5], [10, 6, 0]],
      [cylinder, 1, [47, 8, -28], [53, 12, -22]],
      [sphere, 1, [0, 2, -3], [2, 4, -1]],
      [union, 3, [0, 0, -30], [60, 12, 0]],
    ];
    for (const [shape, parts, min, max] of cases) {
      const geoms = shapeToGeometry(shape);
      expect(geoms).toHaveLength(parts);
      for (const g of geoms) {
        expect(g.getAttribute("position").count).toBeGreaterThan(0);
      }
      expectBox(bounds(geoms), min, max);
    }
  });

  it("world_uvs_scale_with_size", () => {
    const [g] = shapeToGeometry({
      type: "box",
      min: { x: 0, y: 0, z: 0 },
      max: { x: 8, y: 2, z: 4 },
    });
    if (g === undefined) throw new Error("no geometry");
    applyWorldUVs(g, 2);
    const uv = g.getAttribute("uv");
    let maxU = 0;
    for (let i = 0; i < uv.count; i++) maxU = Math.max(maxU, uv.getX(i), uv.getY(i));
    // The longest side is 8 m: 4 tiles of 2 m.
    expect(maxU).toBeCloseTo(4, 5);
  });

  it("verdict_styles_are_distinct_and_unknown_is_not_green", () => {
    const styles = Object.values(VERDICT_STYLES).map((s) => `${s.pattern}/${s.edges}`);
    expect(new Set(styles).size).toBe(4);
    const patterns = Object.values(VERDICT_STYLES).map((s) => s.pattern);
    expect(new Set(patterns).size).toBe(4);
    expect(VERDICT_STYLES.unknown.pattern).not.toBe(VERDICT_STYLES.green.pattern);
    expect(VERDICT_STYLES.unknown.edges).not.toBe(VERDICT_STYLES.green.edges);
  });

  it("verdict_styles_use_the_new_tokens", () => {
    expect(VERDICT_STYLES.green).toMatchObject({ fill: "--ok-bg", line: "--ok" });
    expect(VERDICT_STYLES.conditional).toMatchObject({ fill: "--ctl-bg", line: "--ctl" });
    expect(VERDICT_STYLES.red).toMatchObject({ fill: "--no-bg", line: "--no" });
    expect(VERDICT_STYLES.unknown).toMatchObject({ fill: "--unk-bg", line: "--unk", edges: "dotted" });
  });
});
