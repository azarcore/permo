// Server shapes (metres, z up) as three.js geometry (y up). Geometry is
// built in server coordinates and turned into three's frame in exactly one
// place, `serverToThree`: server (x, y, z) → three (x, z, -y).
// Only the lazily loaded 3D view imports this module.

import {
  Box3,
  BoxGeometry,
  BufferAttribute,
  CylinderGeometry,
  ExtrudeGeometry,
  Shape as Outline,
  SphereGeometry,
  Vector2,
  type BufferGeometry,
} from "three";

import type { Shape } from "../api/events";
import type { VerdictShown } from "../verdict/Verdict";

const CURVE_SEGMENTS = 32;

/** The one server → three frame change: a -90° turn about x. */
function serverToThree(g: BufferGeometry): BufferGeometry {
  return g.rotateX(-Math.PI / 2);
}

/** Geometry of one non-union shape, in server coordinates. */
function inServerFrame(shape: Exclude<Shape, { type: "union" }>): BufferGeometry {
  switch (shape.type) {
    case "box": {
      const { min, max } = shape;
      return new BoxGeometry(max.x - min.x, max.y - min.y, max.z - min.z).translate(
        (min.x + max.x) / 2,
        (min.y + max.y) / 2,
        (min.z + max.z) / 2,
      );
    }
    case "prism": {
      const outline = new Outline(shape.polygon.map(([x, y]) => new Vector2(x, y)));
      return new ExtrudeGeometry(outline, {
        depth: shape.z_max - shape.z_min,
        bevelEnabled: false,
      }).translate(0, 0, shape.z_min);
    }
    case "cylinder": {
      const [cx, cy] = shape.center;
      const h = shape.z_max - shape.z_min;
      // three's cylinder stands on y; the server's on z.
      return new CylinderGeometry(shape.radius, shape.radius, h, CURVE_SEGMENTS)
        .rotateX(Math.PI / 2)
        .translate(cx, cy, (shape.z_min + shape.z_max) / 2);
    }
    case "sphere": {
      const { x, y, z } = shape.center;
      return new SphereGeometry(shape.radius, CURVE_SEGMENTS, CURVE_SEGMENTS / 2).translate(x, y, z);
    }
  }
}

function flatten(shape: Shape): Exclude<Shape, { type: "union" }>[] {
  return shape.type === "union" ? shape.parts.flatMap(flatten) : [shape];
}

/** One geometry per solid part of `shape` (unions flattened), in three's y-up frame. */
export function shapeToGeometry(shape: Shape): BufferGeometry[] {
  return flatten(shape).map((part) => serverToThree(inServerFrame(part)));
}

/** The bounds of every geometry together (empty for none). */
export function boundsOf(geoms: readonly BufferGeometry[]): Box3 {
  const out = new Box3();
  for (const g of geoms) {
    g.computeBoundingBox();
    if (g.boundingBox !== null) out.union(g.boundingBox);
  }
  return out;
}

/**
 * Replaces the UVs with a box projection in world units (one texture tile
 * per `tile` metres), so a verdict's fill pattern has the same scale on
 * every shape, whatever its size.
 */
export function applyWorldUVs(g: BufferGeometry, tile: number): void {
  const pos = g.getAttribute("position");
  if (g.getAttribute("normal") === undefined) g.computeVertexNormals();
  const normal = g.getAttribute("normal");
  const uv = new Float32Array(pos.count * 2);
  for (let i = 0; i < pos.count; i++) {
    const nx = Math.abs(normal.getX(i));
    const ny = Math.abs(normal.getY(i));
    const nz = Math.abs(normal.getZ(i));
    let u: number;
    let v: number;
    if (nx >= ny && nx >= nz) {
      u = pos.getZ(i);
      v = pos.getY(i);
    } else if (ny >= nz) {
      u = pos.getX(i);
      v = pos.getZ(i);
    } else {
      u = pos.getX(i);
      v = pos.getY(i);
    }
    uv[i * 2] = u / tile;
    uv[i * 2 + 1] = v / tile;
  }
  g.setAttribute("uv", new BufferAttribute(uv, 2));
}

/** A verdict's fill pattern in the 3D view. */
export type FillPattern = "plain" | "stripes" | "hatch" | "dots";

export interface VerdictStyle {
  pattern: FillPattern;
  /** "dotted" marks "not current", as the plans' dotted outline. */
  edges: "solid" | "dotted";
  /** CSS custom properties (theme tokens) for the fill and the pattern and edges. */
  fill: string;
  line: string;
}

/**
 * How each shown verdict is drawn besides its colour, so no two look alike
 * to a colour-blind user; above all "not current" never looks like green.
 * The colours are the plans' tokens, read from CSS at run time.
 */
export const VERDICT_STYLES: Readonly<Record<VerdictShown, VerdictStyle>> = {
  green: { pattern: "plain", edges: "solid", fill: "--ok-bg", line: "--ok" },
  conditional: { pattern: "stripes", edges: "solid", fill: "--ctl-bg", line: "--ctl" },
  red: { pattern: "hatch", edges: "solid", fill: "--no-bg", line: "--no" },
  unknown: { pattern: "dots", edges: "dotted", fill: "--unk-bg", line: "--unk" },
};
