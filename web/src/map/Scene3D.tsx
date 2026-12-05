// The 3D view, as a cutaway model (lazily loaded: with shapes.ts, the only
// module that pulls in three.js and react-three-fiber). Each level is an
// opaque slab, pulled apart from the next by levelGap (which scales with the
// building); rooms are solid volumes in their verdict's fill, pattern and edge style (colour is never the only
// signal; a room with no current verdict is grey "not current"); work under
// a permit is a white block and closed areas have dashed edges. A room a
// locked-out system serves carries an ink hatch and a padlock (not a verdict
// colour), behind "Show isolations"; a room whose air is unsafe carries wavy
// ink lines and a gas symbol likewise, behind "Show unsafe air". The sheet is
// a cyanotype blueprint (spec §2c): blue ground, white line work, a drafting
// grid, dimension lines, column lines and a north arrow.
// No workers, fonts or network assets (strict CSP): level names and datums
// are an HTML overlay placed by projecting points through the camera.

import { Canvas, useFrame, useThree, type ThreeEvent } from "@react-three/fiber";
import { LockIcon, RotateCcwIcon, WindIcon } from "lucide-react";
import { useCallback, useEffect, useId, useMemo, useRef, useState, type RefObject } from "react";
import {
  Box3,
  type Camera,
  CanvasTexture,
  Color,
  DoubleSide,
  EdgesGeometry,
  BufferGeometry,
  Float32BufferAttribute,
  PerspectiveCamera,
  RepeatWrapping,
  SRGBColorSpace,
  Vector3,
  type LineSegments,
} from "three";
import { OrbitControls } from "three/examples/jsm/controls/OrbitControls.js";
import { LineMaterial } from "three/examples/jsm/lines/LineMaterial.js";
import { LineSegments2 } from "three/examples/jsm/lines/LineSegments2.js";
import { LineSegmentsGeometry } from "three/examples/jsm/lines/LineSegmentsGeometry.js";

import { Button } from "@/components/ui/button";
import { Checkbox } from "@/components/ui/checkbox";
import { Label } from "@/components/ui/label";

import type { Shape } from "../api/events";
import { copy } from "../copy";
import { shownVerdict, verdictLabel, type VerdictShown } from "../verdict/Verdict";
import { columnLines, dimensionLines, footprintOf, screenAngle } from "./blueprint";
import { centredLabelShown, centredLabelX, cutawayLayout, labelAnchor, labelPoint, offsetForVolume, toThree } from "./cutaway";
import { bounds3, zOnSheet } from "./plan";
import { applyWorldUVs, shapeToGeometry, VERDICT_STYLES, type FillPattern } from "./shapes";
import type { MapViewProps } from "./view";

/** Metres per tile of a fill pattern. */
const PATTERN_TILE_M = 2;
/** Pointer travel (px) above which a press is a drag, not a click. */
const CLICK_SLOP_PX = 5;
const EDGE_THRESHOLD_DEG = 30;
/** From the target towards the camera, in three's frame (x, up, toward the viewer). */
const CAMERA_DIRECTION = [0.7, 0.55, 1] as const;
const ROOM_OPACITY = 0.9;
/** The selection: a white halo under a dark line, so it shows on the blue and on pale rooms. */
const HALO_WIDTH_PX = 5;
const SELECTED_WIDTH_PX = 2;
const SELECTION_INK = "#14172B";
const HALO_INK = "#FFFFFF";
/** Draw order among see-through things: rooms, the lockout hatch, permits, then the selection (halo, then line). */
const ORDER_LOCKOUT = 1;
const ORDER_PERMIT = 2;
const ORDER_HALO = 3;
const ORDER_SELECTION = 4;
/** How far the dimension lines stand off the slab: the larger of this and a share of its larger side. */
const DIMENSION_OFFSET_M = 1.5;
const DIMENSION_OFFSET_SHARE = 0.08;

/** Server +y (north) in three's frame. */
const NORTH_THREE = new Vector3(0, 0, -1);

const VERDICTS = ["green", "conditional", "red", "unknown"] as const;

interface Palette {
  paper: string;
  sheet: string;
  ink: string;
  ink2: string;
  line: string;
  draw: string;
  bpSheet: string;
  bpInk: string;
  bpLine: string;
  bpGridMajor: string;
  bpGridMinor: string;
  bpSlab: string;
  fill: Record<VerdictShown, string>;
  edge: Record<VerdictShown, string>;
}

/**
 * Fallbacks: the token values, should the stylesheet not be loaded. Keep in
 * step with the token table in theme.css (web/src/theme.test.ts pins those).
 */
const TOKEN_FALLBACK: Record<string, string> = {
  "--paper": "#F2F4F5",
  "--sheet": "#FFFFFF",
  "--ink": "#18202B",
  "--ink-2": "#4A5563",
  "--line": "#C9D1D8",
  "--draw": "#7E8C99",
  "--ok": "#1E7A4C",
  "--ok-bg": "#E3F2EA",
  "--ctl": "#A35F00",
  "--ctl-bg": "#FBEFD9",
  "--no": "#B0281F",
  "--no-bg": "#FBE5E2",
  "--unk": "#7D8790",
  "--unk-bg": "#ECEEF0",
  "--bp-sheet": "#0F3E7C",
  "--bp-ink": "#EAF2FF",
  "--bp-ink-2": "#ADC0DA",
  "--bp-line": "#728FB7",
  "--bp-grid-major": "#2C558C",
  "--bp-grid-minor": "#1B4883",
  "--bp-slab": "#1D4A84",
};

function readPalette(): Palette {
  const css = getComputedStyle(document.documentElement);
  const v = (name: string) => css.getPropertyValue(name).trim() || (TOKEN_FALLBACK[name] ?? "#808080");
  const per = (pick: (s: (typeof VERDICT_STYLES)[VerdictShown]) => string) =>
    Object.fromEntries(VERDICTS.map((k) => [k, v(pick(VERDICT_STYLES[k]))])) as Record<VerdictShown, string>;
  return {
    paper: v("--paper"),
    sheet: v("--sheet"),
    ink: v("--ink"),
    ink2: v("--ink-2"),
    line: v("--line"),
    draw: v("--draw"),
    bpSheet: v("--bp-sheet"),
    bpInk: v("--bp-ink"),
    bpLine: v("--bp-line"),
    bpGridMajor: v("--bp-grid-major"),
    bpGridMinor: v("--bp-grid-minor"),
    bpSlab: v("--bp-slab"),
    fill: per((s) => s.fill),
    edge: per((s) => s.line),
  };
}

/** The theme's colours (there is no dark mode, so they are read once). */
function usePalette(): Palette {
  const [palette] = useState(readPalette);
  return palette;
}

/** A tileable fill: the verdict's pale fill with its pattern in the verdict colour. */
function makeFill(kind: FillPattern, fill: string, line: string): CanvasTexture {
  const size = 64;
  const canvas = document.createElement("canvas");
  canvas.width = size;
  canvas.height = size;
  const ctx = canvas.getContext("2d");
  if (ctx !== null) {
    ctx.fillStyle = fill;
    ctx.fillRect(0, 0, size, size);
    ctx.fillStyle = line;
    ctx.strokeStyle = line;
    ctx.lineWidth = kind === "hatch" ? 4 : 6;
    const diagonal = (flip: boolean) => {
      for (let o = -size; o <= size; o += size / 2) {
        ctx.beginPath();
        if (flip) {
          ctx.moveTo(o, 0);
          ctx.lineTo(o + size, size);
        } else {
          ctx.moveTo(o, size);
          ctx.lineTo(o + size, 0);
        }
        ctx.stroke();
      }
    };
    if (kind === "dots") {
      for (const [x, y] of [
        [16, 16],
        [48, 48],
      ] as const) {
        ctx.beginPath();
        ctx.arc(x, y, 5, 0, 2 * Math.PI);
        ctx.fill();
      }
    } else if (kind !== "plain") {
      diagonal(false);
      if (kind === "hatch") diagonal(true);
    }
  }
  const texture = new CanvasTexture(canvas);
  texture.colorSpace = SRGBColorSpace;
  texture.wrapS = RepeatWrapping;
  texture.wrapT = RepeatWrapping;
  return texture;
}

/** The locked-out hatch: ink lines on transparent, laid over the room's own fill. */
function makeLockFill(ink: string): CanvasTexture {
  const size = 64;
  const canvas = document.createElement("canvas");
  canvas.width = size;
  canvas.height = size;
  const ctx = canvas.getContext("2d");
  if (ctx !== null) {
    ctx.strokeStyle = ink;
    ctx.lineWidth = 3;
    for (let o = -size; o <= size; o += size / 4) {
      ctx.beginPath();
      ctx.moveTo(o, 0);
      ctx.lineTo(o + size, size);
      ctx.stroke();
    }
  }
  const texture = new CanvasTexture(canvas);
  texture.colorSpace = SRGBColorSpace;
  texture.wrapS = RepeatWrapping;
  texture.wrapT = RepeatWrapping;
  return texture;
}

function useLockFill(p: Palette): CanvasTexture {
  const fill = useMemo(() => makeLockFill(p.ink2), [p]);
  useEffect(() => () => fill.dispose(), [fill]);
  return fill;
}

/** The unsafe-air marking: wavy ink lines on transparent, laid over the room's own fill. */
function makeGasFill(ink: string): CanvasTexture {
  const size = 64;
  const canvas = document.createElement("canvas");
  canvas.width = size;
  canvas.height = size;
  const ctx = canvas.getContext("2d");
  if (ctx !== null) {
    ctx.strokeStyle = ink;
    ctx.lineWidth = 3;
    for (let y = size / 8; y < size; y += size / 4) {
      ctx.beginPath();
      ctx.moveTo(0, y);
      for (let x = 0; x < size; x += size / 4) {
        ctx.quadraticCurveTo(x + size / 16, y - size / 12, x + size / 8, y);
        ctx.quadraticCurveTo(x + (3 * size) / 16, y + size / 12, x + size / 4, y);
      }
      ctx.stroke();
    }
  }
  const texture = new CanvasTexture(canvas);
  texture.colorSpace = SRGBColorSpace;
  texture.wrapS = RepeatWrapping;
  texture.wrapT = RepeatWrapping;
  return texture;
}

function useGasFill(p: Palette): CanvasTexture {
  const fill = useMemo(() => makeGasFill(p.ink2), [p]);
  useEffect(() => () => fill.dispose(), [fill]);
  return fill;
}

/**
 * A marked room (locked out, or unsafe air): an ink texture on its faces and
 * dashed ink edges, over its verdict.
 */
function InkOverlay({ shape, palette, fill }: { shape: Shape; palette: Palette; fill: CanvasTexture }) {
  const { geoms, edges } = useShapeGeometry(shape, true);
  return (
    <group>
      {geoms.map((g, i) => (
        <mesh key={i} geometry={g} renderOrder={ORDER_LOCKOUT} raycast={() => null}>
          <meshBasicMaterial
            map={fill}
            transparent
            depthWrite={false}
            side={DoubleSide}
            polygonOffset
            polygonOffsetFactor={-1}
            polygonOffsetUnits={-1}
          />
        </mesh>
      ))}
      {edges.map((e, i) => (
        <lineSegments key={i} geometry={e} ref={measure} renderOrder={ORDER_LOCKOUT}>
          <lineDashedMaterial color={palette.ink2} dashSize={0.3} gapSize={0.2} />
        </lineSegments>
      ))}
    </group>
  );
}

type Fills = Record<VerdictShown, CanvasTexture | null>;

function useFills(p: Palette): Fills {
  const fills = useMemo<Fills>(() => {
    const out = {} as Fills;
    for (const k of VERDICTS) {
      const style = VERDICT_STYLES[k];
      out[k] = style.pattern === "plain" ? null : makeFill(style.pattern, p.fill[k], p.edge[k]);
    }
    return out;
  }, [p]);
  useEffect(
    () => () => {
      for (const t of Object.values(fills)) t?.dispose();
    },
    [fills],
  );
  return fills;
}

/** Geometry (with edges) of a shape, disposed when no longer used. */
function useShapeGeometry(shape: Shape, withFill: boolean) {
  const geoms = useMemo(() => {
    const gs = shapeToGeometry(shape);
    if (withFill) for (const g of gs) applyWorldUVs(g, PATTERN_TILE_M);
    return gs;
  }, [shape, withFill]);
  const edges = useMemo(() => geoms.map((g) => new EdgesGeometry(g, EDGE_THRESHOLD_DEG)), [geoms]);
  useEffect(
    () => () => {
      for (const g of geoms) g.dispose();
      for (const e of edges) e.dispose();
    },
    [geoms, edges],
  );
  return { geoms, edges };
}

/** Dashed lines need per-vertex distances. */
function measure(line: LineSegments | null) {
  line?.computeLineDistances();
}

/** Thick edges (WebGL lines are one pixel wide): the selection. */
function WideEdges({
  edges,
  colour,
  widthPx,
  order,
}: {
  edges: readonly EdgesGeometry[];
  colour: string;
  widthPx: number;
  order: number;
}) {
  const size = useThree((s) => s.size);
  const lines = useMemo(
    () =>
      edges.map((e) => {
        const line = new LineSegments2(
          new LineSegmentsGeometry().fromEdgesGeometry(e),
          new LineMaterial({ color: new Color(colour), linewidth: widthPx }),
        );
        line.renderOrder = order;
        return line;
      }),
    [edges, colour, widthPx, order],
  );
  useEffect(() => {
    for (const l of lines) l.material.resolution.set(size.width, size.height);
  }, [lines, size]);
  useEffect(
    () => () => {
      for (const l of lines) {
        l.geometry.dispose();
        l.material.dispose();
      }
    },
    [lines],
  );
  return (
    <>
      {lines.map((l, i) => (
        <primitive key={i} object={l} />
      ))}
    </>
  );
}

/** The selection outline: a white halo with the dark line over it. */
function Selection({ edges }: { edges: readonly EdgesGeometry[] }) {
  return (
    <>
      <WideEdges edges={edges} colour={HALO_INK} widthPx={HALO_WIDTH_PX} order={ORDER_HALO} />
      <WideEdges edges={edges} colour={SELECTION_INK} widthPx={SELECTED_WIDTH_PX} order={ORDER_SELECTION} />
    </>
  );
}

function clickTo(id: string, onSelect: (space: string) => void) {
  return (e: ThreeEvent<MouseEvent>) => {
    if (e.delta > CLICK_SLOP_PX) return;
    e.stopPropagation();
    onSelect(id);
  };
}

/**
 * A room: a solid volume. A space that holds others is edges only: no
 * fill, and clicks pass through to the rooms inside.
 */
function Room({
  id,
  shape,
  verdict,
  edgesOnly,
  selected,
  palette,
  fills,
  onSelect,
}: {
  id: string;
  shape: Shape;
  verdict: VerdictShown;
  edgesOnly: boolean;
  selected: boolean;
  palette: Palette;
  fills: Fills;
  onSelect(space: string): void;
}) {
  const { geoms, edges } = useShapeGeometry(shape, !edgesOnly);
  const style = VERDICT_STYLES[verdict];
  const map = fills[verdict];
  // A container is not a room: its edges are the neutral drawing colour, not a verdict's.
  const edge = edgesOnly ? palette.bpLine : palette.edge[verdict];
  const onClick = clickTo(id, onSelect);
  return (
    <group>
      {!edgesOnly &&
        geoms.map((g, i) => (
          <mesh key={i} geometry={g} onClick={onClick}>
            <meshLambertMaterial
              // A new material when the fill changes (a map cannot be added in place).
              key={verdict}
              color={map === null ? palette.fill[verdict] : "#ffffff"}
              map={map}
              transparent
              opacity={ROOM_OPACITY}
              depthWrite={false}
              side={DoubleSide}
            />
          </mesh>
        ))}
      {edges.map((e, i) => (
        <lineSegments key={`${verdict}-${i}`} geometry={e} ref={measure}>
          {style.edges === "dotted" ? (
            <lineDashedMaterial color={edge} dashSize={0.15} gapSize={0.35} />
          ) : (
            <lineBasicMaterial color={edge} />
          )}
        </lineSegments>
      ))}
      {selected && <Selection edges={edges} />}
    </group>
  );
}

/** A level's floor slab under its rooms. */
function Slab({
  id,
  shape,
  selected,
  palette,
  onSelect,
}: {
  id: string;
  shape: Shape;
  selected: boolean;
  palette: Palette;
  onSelect(space: string): void;
}) {
  const { geoms, edges } = useShapeGeometry(shape, false);
  const onClick = clickTo(id, onSelect);
  return (
    <group>
      {geoms.map((g, i) => (
        <mesh key={i} geometry={g} onClick={onClick}>
          <meshLambertMaterial color={palette.bpSlab} />
        </mesh>
      ))}
      {edges.map((e, i) => (
        <lineSegments key={i} geometry={e}>
          <lineBasicMaterial color={palette.bpInk} />
        </lineSegments>
      ))}
      {selected && <Selection edges={edges} />}
    </group>
  );
}

/** Work under a permit: a solid white block with sheet-blue edges, drawn over the rooms it is in. */
function PermitBlock({ shape, palette }: { shape: Shape; palette: Palette }) {
  const { geoms, edges } = useShapeGeometry(shape, false);
  return (
    <group>
      {geoms.map((g, i) => (
        <mesh key={i} geometry={g} renderOrder={ORDER_PERMIT}>
          {/* Unlit, so the block is white from every side. */}
          <meshBasicMaterial color="#ffffff" transparent opacity={1} />
        </mesh>
      ))}
      {edges.map((e, i) => (
        <lineSegments key={i} geometry={e} renderOrder={ORDER_PERMIT}>
          <lineBasicMaterial color={palette.bpSheet} />
        </lineSegments>
      ))}
    </group>
  );
}

/** A closed area: dashed edges. */
function AreaOutline({ shape, palette }: { shape: Shape; palette: Palette }) {
  const { edges } = useShapeGeometry(shape, false);
  return (
    <group>
      {edges.map((e, i) => (
        <lineSegments key={i} geometry={e} ref={measure}>
          <lineDashedMaterial color={palette.bpLine} dashSize={0.6} gapSize={0.4} />
        </lineSegments>
      ))}
    </group>
  );
}

/** Frames `bounds` and lets the user orbit, pan and zoom around it. */
function CameraRig({
  bounds,
  reset,
  controlsRef,
}: {
  bounds: Box3;
  reset: number;
  controlsRef: RefObject<OrbitControls | null>;
}) {
  const { camera, gl, invalidate, size } = useThree();
  const aspect = size.height > 0 ? size.width / size.height : 1;
  useEffect(() => {
    const center = bounds.isEmpty() ? new Vector3() : bounds.getCenter(new Vector3());
    const radius = bounds.isEmpty() ? 10 : Math.max(bounds.getSize(new Vector3()).length() / 2, 1);
    // Far enough that the bounding sphere fits the narrower field of view.
    const vFov = camera instanceof PerspectiveCamera ? (camera.fov * Math.PI) / 180 : Math.PI / 4;
    const hFov = 2 * Math.atan(Math.tan(vFov / 2) * aspect);
    const distance = radius / Math.sin(Math.min(vFov, hFov) / 2);
    // A low three-quarter view from the front right (server -y, +x), about
    // 24° above the horizon, so the gaps between the lifted levels show.
    const direction = new Vector3(CAMERA_DIRECTION[0], CAMERA_DIRECTION[1], CAMERA_DIRECTION[2]).normalize();
    camera.position.copy(center).addScaledVector(direction, distance);
    camera.near = distance / 100;
    camera.far = distance * 10;
    camera.updateProjectionMatrix();
    const controls = new OrbitControls(camera, gl.domElement);
    controls.target.copy(center);
    controls.maxDistance = distance * 3;
    controls.update();
    controlsRef.current = controls;
    const redraw = () => invalidate();
    controls.addEventListener("change", redraw);
    invalidate();
    return () => {
      controls.removeEventListener("change", redraw);
      controls.dispose();
      if (controlsRef.current === controls) controlsRef.current = null;
    };
  }, [bounds, camera, gl, invalidate, aspect, reset, controlsRef]);
  return null;
}

function Ground({ bounds, palette }: { bounds: Box3; palette: Palette }) {
  if (bounds.isEmpty()) return null;
  const center = bounds.getCenter(new Vector3());
  const size = bounds.getSize(new Vector3());
  const span = Math.ceil(Math.max(size.x, size.z) * 1.4);
  // The fine step is 1 m for a building and grows by tens for a campus, so there are never thousands of lines.
  const step = Math.max(1, 10 ** Math.floor(Math.log10(span / 50)));
  const minorDivisions = Math.max(1, Math.round(span / step));
  const divisions = Math.max(1, Math.round(span / (5 * step)));
  // A drafting grid: a fine line every `step`, a stronger one every 5 steps (a little above the fine ones).
  return (
    <>
      <gridHelper
        key={`minor-${span}-${palette.bpGridMinor}`}
        args={[span, minorDivisions, palette.bpGridMinor, palette.bpGridMinor]}
        position={[center.x, bounds.min.y - 0.02, center.z]}
      />
      <gridHelper
        key={`major-${span}-${palette.bpGridMajor}`}
        args={[span, divisions, palette.bpGridMajor, palette.bpGridMajor]}
        position={[center.x, bounds.min.y - 0.01, center.z]}
      />
    </>
  );
}

/** A level's label beside its slab: anchor candidates in three's frame. */
interface Label {
  key: string;
  name: string;
  datum: string;
  corners: Vector3[];
  /** A dimension text: centred on its point, not beside the slab. */
  centred?: boolean;
  /** A locked-out room's padlock (centred on the room's top). */
  lock?: boolean;
  /** An unsafe room's gas symbol (beside the room's top centre). */
  gas?: boolean;
}

/**
 * Moves each level's label to the left of its slab: to whichever of the
 * slab's four corners is leftmost on screen, so labels stay beside their own
 * slab, at its height, however the model is turned.
 */
function LabelProjector({
  labels,
  elements,
  avoid,
}: {
  labels: readonly Label[];
  elements: RefObject<Map<string, HTMLElement>>;
  /** The north arrow's box: level labels keep clear of it. */
  avoid: RefObject<HTMLElement | null>;
}) {
  const { camera, size, invalidate } = useThree();
  const point = useMemo(() => new Vector3(), []);
  const place = useCallback(
    (cam: Camera, width: number, height: number) => {
      // useFrame runs before the render that refreshes the view matrix, so
      // without this the labels would use the previous frame's camera.
      cam.updateMatrixWorld();
      // Read every width first, then write styles, so layout is not redone per label.
      const widths = labels.map((l) => elements.current.get(l.key)?.offsetWidth ?? 0);
      const heights = labels.map((l) => elements.current.get(l.key)?.offsetHeight ?? 0);
      const box = avoid.current;
      const clear = box === null ? undefined : { w: box.offsetLeft + box.offsetWidth, h: box.offsetTop + box.offsetHeight };
      labels.forEach((l, i) => {
        const el = elements.current.get(l.key);
        if (el === undefined) return;
        const best = labelPoint(
          l.corners.map((c) => {
            point.copy(c).project(cam);
            return { x: point.x, y: point.y, z: point.z };
          }),
          width,
          height,
        );
        const w = widths[i] ?? 0;
        // A dimension text whose point is well outside the canvas would point at nothing: hide it.
        const shown = best !== null && (l.centred !== true || centredLabelShown(best.x, w, width));
        el.style.visibility = shown ? "visible" : "hidden";
        if (best === null || !shown) return;
        if (l.centred === true) {
          const x = centredLabelX(best.x, w, width);
          el.style.transform = `translate(${x.toFixed(1)}px, ${best.y.toFixed(1)}px) translate(-50%, -50%)`;
        } else {
          // Right edge at the slab's corner, but never cut off by the canvas's left edge.
          const at = labelAnchor(best, w, 8, { height, labelHeight: heights[i] ?? 0, avoid: clear });
          el.style.transform = `translate(${at.x.toFixed(1)}px, ${at.y.toFixed(1)}px) translate(-100%, -50%)`;
        }
      });
    },
    [labels, elements, avoid, point],
  );
  useFrame((state) => place(state.camera, state.size.width, state.size.height));
  // Also on mount and whenever the labels change, not only on the next frame.
  useEffect(() => {
    place(camera, size.width, size.height);
    invalidate();
  }, [place, camera, size, invalidate]);
  return null;
}

/**
 * Turns the north arrow with the model: the angle on screen of one metre of
 * server +y (three's -z) at the middle of the model. Written to the element
 * directly, as the labels are, so no React state changes per frame.
 */
function NorthProjector({
  bounds,
  controls,
  box,
  arrow,
}: {
  bounds: Box3;
  controls: RefObject<OrbitControls | null>;
  box: RefObject<HTMLElement | null>;
  arrow: RefObject<HTMLElement | null>;
}) {
  const { camera, size, invalidate } = useThree();
  const from = useMemo(() => new Vector3(), []);
  const to = useMemo(() => new Vector3(), []);
  const turn = useCallback(
    (cam: Camera, width: number, height: number) => {
      const el = arrow.current;
      if (el === null) return;
      cam.updateMatrixWorld();
      // From what the camera orbits (it moves when panned); the model's middle before the controls exist.
      if (controls.current !== null) from.copy(controls.current.target);
      else bounds.getCenter(from); // the origin when empty
      to.copy(from).add(NORTH_THREE);
      from.project(cam);
      to.project(cam);
      // Behind the camera the arrow would point the wrong way: hide it.
      const visible = Math.abs(from.z) <= 1 && Math.abs(to.z) <= 1;
      if (box.current !== null) box.current.style.visibility = visible ? "visible" : "hidden";
      const px = (p: Vector3) => ({ x: ((p.x + 1) / 2) * width, y: ((1 - p.y) / 2) * height });
      el.style.transform = `rotate(${screenAngle(px(from), px(to)).toFixed(1)}deg)`;
    },
    [bounds, controls, box, arrow, from, to],
  );
  useFrame((state) => turn(state.camera, state.size.width, state.size.height));
  useEffect(() => {
    turn(camera, size.width, size.height);
    invalidate();
  }, [turn, camera, size, invalidate]);
  return null;
}

/** Line segments between pairs of points (three's frame). */
function Segments({
  points,
  colour,
  dashed,
}: {
  points: readonly Vector3[];
  colour: string;
  dashed?: { dash: number; gap: number };
}) {
  const geometry = useMemo(() => {
    const g = new BufferGeometry();
    g.setAttribute("position", new Float32BufferAttribute(points.flatMap((p) => p.toArray()), 3));
    return g;
  }, [points]);
  useEffect(() => () => geometry.dispose(), [geometry]);
  return (
    // Keyed by geometry: a new geometry remounts, so measure() runs for it too.
    <lineSegments key={geometry.uuid} geometry={geometry} ref={measure}>
      {dashed === undefined ? (
        <lineBasicMaterial color={colour} />
      ) : (
        <lineDashedMaterial color={colour} dashSize={dashed.dash} gapSize={dashed.gap} />
      )}
    </lineSegments>
  );
}

/** The drawing details, in three's frame, built from the shown levels. */
interface Drawing {
  dimensions: Vector3[];
  extensions: Vector3[];
  columns: Vector3[];
  /** Dimension texts, as labels placed by the projector. */
  labels: Label[];
}

function buildDrawing(slabs: ReturnType<typeof cutawayLayout>["slabs"]): Drawing {
  const out: Drawing = { dimensions: [], extensions: [], columns: [], labels: [] };
  const lowest = slabs.at(-1);
  const highest = slabs[0];
  if (lowest === undefined || highest === undefined) return out;
  const v = (p: readonly [number, number, number]) => new Vector3(...toThree(p));
  const zLow = lowest.corners[0]?.[2] ?? 0;
  const zHigh = highest.corners[0]?.[2] ?? zLow;
  const own = footprintOf([lowest.shape]);
  if (own !== null) {
    const off = Math.max(DIMENSION_OFFSET_M, DIMENSION_OFFSET_SHARE * Math.max(own.maxX - own.minX, own.maxY - own.minY));
    // Width stands off the front edge (south), depth the right edge (east).
    const shifts: [number, number][] = [
      [0, -off],
      [off, 0],
    ];
    dimensionLines(own, zLow).forEach((d, i) => {
      const [dx, dy] = shifts[i] ?? [0, 0];
      const a: [number, number, number] = [d.from[0] + dx, d.from[1] + dy, d.from[2]];
      const b: [number, number, number] = [d.to[0] + dx, d.to[1] + dy, d.to[2]];
      out.dimensions.push(v(a), v(b));
      out.extensions.push(v(d.from), v(a), v(d.to), v(b));
      const mid: [number, number, number] = [(a[0] + b[0]) / 2, (a[1] + b[1]) / 2, a[2]];
      out.labels.push({ key: `dim\u0000${i}`, name: d.label, datum: "", corners: [v(mid)], centred: true });
    });
  }
  const all = footprintOf(slabs.map((s) => s.shape));
  if (all !== null) for (const c of columnLines(all, zLow, zHigh, slabs.length)) out.columns.push(v(c.from), v(c.to));
  return out;
}

/** Server (x, y, z) bounds, lifted by `dz`, into three's frame (x, z, -y). */
function addBounds(out: Box3, shape: Shape, dz: number): void {
  const b = bounds3(shape);
  out.expandByPoint(new Vector3(b.min[0], b.min[2] + dz, -b.max[1]));
  out.expandByPoint(new Vector3(b.max[0], b.max[2] + dz, -b.min[1]));
}

const LEGEND: { verdict: VerdictShown; pattern?: string }[] = [
  { verdict: "green" },
  { verdict: "conditional", pattern: copy.map.patternConditional },
  { verdict: "red", pattern: copy.map.patternRed },
  { verdict: "unknown", pattern: copy.map.patternUnknown },
];

let webglAvailable: boolean | undefined;

/** Whether this browser can make a WebGL context (asked once, then freed). */
function hasWebGL(): boolean {
  if (webglAvailable === undefined) {
    try {
      const canvas = document.createElement("canvas");
      const gl = canvas.getContext("webgl2") ?? canvas.getContext("webgl");
      webglAvailable = gl !== null;
      gl?.getExtension("WEBGL_lose_context")?.loseContext();
    } catch {
      webglAvailable = false;
    }
  }
  return webglAvailable;
}

function Cutaway({
  spaces,
  level,
  verdicts,
  current,
  selected,
  onSelect,
  permits,
  areas,
  lockedOut,
  unsafeAir,
}: MapViewProps) {
  const uid = useId();
  const palette = usePalette();
  const fills = useFills(palette);
  const lockFill = useLockFill(palette);
  const gasFill = useGasFill(palette);
  const [showUnsafe, setShowUnsafe] = useState(true);
  const [showPermits, setShowPermits] = useState(true);
  const [showAreas, setShowAreas] = useState(true);
  const [showIsolations, setShowIsolations] = useState(true);
  const [reset, setReset] = useState(0);
  const labelElements = useRef(new Map<string, HTMLElement>());
  const northBox = useRef<HTMLDivElement>(null);
  const northArrow = useRef<HTMLDivElement>(null);
  const controlsRef = useRef<OrbitControls | null>(null);

  const layout = useMemo(() => cutawayLayout(spaces, level), [spaces, level]);
  const onShown = (shape: Shape) => {
    if (level === null) return true;
    const b = bounds3(shape);
    return layout.shown.some((s) => zOnSheet(s.drawMin, s.drawMax, b.min[2], b.max[2]));
  };
  const shownPermits = permits.filter((p) => onShown(p.volume));
  const shownAreas = areas.filter((a) => onShown(a.volume));
  const lockedRooms = useMemo(
    () => layout.rooms.filter((r) => !r.edgesOnly && lockedOut?.has(r.space.id) === true),
    [layout, lockedOut],
  );
  const unsafeRooms = useMemo(
    () => layout.rooms.filter((r) => !r.edgesOnly && unsafeAir?.has(r.space.id) === true),
    [layout, unsafeAir],
  );

  const boundsNow = new Box3();
  for (const sheet of layout.shown) {
    // The slab under the floor up to the level's ceiling.
    if (sheet.level === null) continue;
    const dz = layout.offsets.get(sheet.level.id) ?? 0;
    for (const slab of layout.slabs.filter((x) => x.id === sheet.level?.id)) addBounds(boundsNow, slab.shape, dz);
    addBounds(boundsNow, sheet.level.shape, dz);
  }
  for (const r of layout.rooms) addBounds(boundsNow, r.space.shape, r.dz);
  // The camera is framed again only when the bounds really change.
  const boundsKey = boundsNow.isEmpty() ? "" : [...boundsNow.min.toArray(), ...boundsNow.max.toArray()].join(",");
  const bounds = useMemo(() => {
    const n = boundsKey === "" ? [] : boundsKey.split(",").map(Number);
    const [x0 = 0, y0 = 0, z0 = 0, x1 = 0, y1 = 0, z1 = 0] = n;
    return n.length === 6 ? new Box3(new Vector3(x0, y0, z0), new Vector3(x1, y1, z1)) : new Box3();
  }, [boundsKey]);

  const drawing = useMemo(() => buildDrawing(layout.slabs), [layout]);
  // Levels only: "Other" has no slab and no label. Then the dimension texts.
  const labels: Label[] = useMemo(
    () => [
      ...layout.slabs.map((slab) => ({
        key: slab.id,
        name: slab.name,
        datum: slab.datum,
        corners: slab.corners.map((c) => new Vector3(...toThree(c))),
      })),
      ...drawing.labels,
      // A padlock over each locked-out room. The canvas and this overlay are
      // aria-hidden: the space list says "Locked out" for each such space.
      ...(showIsolations
        ? lockedRooms.map((r) => {
            const b = bounds3(r.space.shape);
            const top = toThree([(b.min[0] + b.max[0]) / 2, (b.min[1] + b.max[1]) / 2, b.max[2]]);
            return {
              key: `lock-${r.space.id}`,
              name: "",
              datum: "",
              corners: [new Vector3(top[0], top[1] + r.dz, top[2])],
              centred: true,
              lock: true,
            };
          })
        : []),
      // A gas symbol over each room with unsafe air, beside a padlock (the
      // space list says "Unsafe air" for each such space).
      ...(showUnsafe
        ? unsafeRooms.map((r) => {
            const b = bounds3(r.space.shape);
            const top = toThree([b.min[0] * 0.75 + b.max[0] * 0.25, (b.min[1] + b.max[1]) / 2, b.max[2]]);
            return {
              key: `gas-${r.space.id}`,
              name: "",
              datum: "",
              corners: [new Vector3(top[0], top[1] + r.dz, top[2])],
              centred: true,
              gas: true,
            };
          })
        : []),
    ],
    [layout, drawing, showIsolations, lockedRooms, showUnsafe, unsafeRooms],
  );

  return (
    <div className="scene">
      <div className="scene__stage">
        <div className="scene__canvas rounded-2xl" aria-hidden="true">
          <Canvas frameloop="demand" flat dpr={[1, 2]} camera={{ fov: 40 }}>
            <color attach="background" args={[palette.bpSheet]} />
            <ambientLight intensity={2.2} />
            <directionalLight position={[1, 2, 1.5]} intensity={1} />
            <CameraRig bounds={bounds} reset={reset} controlsRef={controlsRef} />
            <Ground bounds={bounds} palette={palette} />
            <LabelProjector labels={labels} elements={labelElements} avoid={northBox} />
            <NorthProjector bounds={bounds} controls={controlsRef} box={northBox} arrow={northArrow} />
            {drawing.extensions.length > 0 && <Segments points={drawing.extensions} colour={palette.bpLine} />}
            {drawing.dimensions.length > 0 && <Segments points={drawing.dimensions} colour={palette.bpInk} />}
            {drawing.columns.length > 0 && (
              <Segments points={drawing.columns} colour={palette.bpLine} dashed={{ dash: 0.6, gap: 0.4 }} />
            )}
            {layout.slabs.map((slab) => (
              <group key={slab.id} position={[0, slab.dz, 0]}>
                <Slab
                  id={slab.id}
                  shape={slab.shape}
                  selected={selected === slab.id}
                  palette={palette}
                  onSelect={onSelect}
                />
              </group>
            ))}
            {layout.rooms.map((r) => (
              <group key={r.space.id} position={[0, r.dz, 0]}>
                <Room
                  id={r.space.id}
                  shape={r.space.shape}
                  verdict={shownVerdict(verdicts.get(r.space.id), current)}
                  edgesOnly={r.edgesOnly}
                  selected={selected === r.space.id}
                  palette={palette}
                  fills={fills}
                  onSelect={onSelect}
                />
              </group>
            ))}
            {showIsolations &&
              lockedRooms.map((r) => (
                <group key={`l-${r.space.id}`} position={[0, r.dz, 0]}>
                  <InkOverlay shape={r.space.shape} palette={palette} fill={lockFill} />
                </group>
              ))}
            {showUnsafe &&
              unsafeRooms.map((r) => (
                <group key={`g-${r.space.id}`} position={[0, r.dz, 0]}>
                  <InkOverlay shape={r.space.shape} palette={palette} fill={gasFill} />
                </group>
              ))}
            {showPermits &&
              shownPermits.map((p) => (
                <group key={`p-${p.id}`} position={[0, offsetForVolume(p.volume, layout.sheets, layout.offsets), 0]}>
                  <PermitBlock shape={p.volume} palette={palette} />
                </group>
              ))}
            {showAreas &&
              shownAreas.map((a) => (
                <group key={`a-${a.area}`} position={[0, offsetForVolume(a.volume, layout.sheets, layout.offsets), 0]}>
                  <AreaOutline shape={a.volume} palette={palette} />
                </group>
              ))}
          </Canvas>
        </div>
        <div className="scene__labels" aria-hidden="true">
          {labels.map((l) => (
            <div
              key={l.key}
              className={l.centred === true ? "scene__label scene__label--centred" : "scene__label"}
              ref={(el) => {
                if (el === null) labelElements.current.delete(l.key);
                else labelElements.current.set(l.key, el);
              }}
            >
              <span className="scene__pill">
                {l.lock === true ? (
                  <LockIcon className="size-3.5" />
                ) : l.gas === true ? (
                  <WindIcon className="size-3.5" />
                ) : l.centred === true ? (
                  l.name
                ) : (
                  <>
                    <span className="scene__level">{l.name}</span>
                    <span className="scene__datum">{l.datum}</span>
                  </>
                )}
              </span>
            </div>
          ))}
          <div className="scene__north" ref={northBox}>
            {/* Only the arrow turns; the N stays upright. */}
            <div ref={northArrow}>
              <svg viewBox="0 0 24 32" width="24" height="32" aria-hidden="true">
                <path d="M12 2 L20 22 L12 17 L4 22 Z" fill="none" stroke="currentColor" strokeWidth="1.6" strokeLinejoin="round" />
                <path d="M12 2 L12 17 L4 22 Z" fill="currentColor" />
              </svg>
            </div>
            <span>N</span>
          </div>
        </div>
        <Button
          variant="outline"
          size="sm"
          className="absolute top-3 right-3 border-white/40 bg-white/20 font-bold text-[var(--bp-ink)] backdrop-blur hover:bg-white/20 hover:text-[var(--bp-ink)] focus-visible:border-white focus-visible:ring-white"
          onClick={() => setReset((n) => n + 1)}
        >
          <RotateCcwIcon aria-hidden="true" />
          {copy.map.resetView}
        </Button>
      </div>
      <p className="mt-2 text-xs text-muted-foreground">{copy.map.view3dHint}</p>
      <div className="mt-3 flex flex-wrap gap-x-6 gap-y-2">
        <div className="flex min-h-9 items-center gap-2">
          <Checkbox id={`${uid}-permits`} checked={showPermits} onCheckedChange={(c) => setShowPermits(c === true)} />
          <Label htmlFor={`${uid}-permits`} className="font-normal">
            {copy.map.showPermits} ({shownPermits.length})
          </Label>
        </div>
        <div className="flex min-h-9 items-center gap-2">
          <Checkbox id={`${uid}-areas`} checked={showAreas} onCheckedChange={(c) => setShowAreas(c === true)} />
          <Label htmlFor={`${uid}-areas`} className="font-normal">
            {copy.map.showAreas} ({shownAreas.length})
          </Label>
        </div>
        <div className="flex min-h-9 items-center gap-2">
          <Checkbox
            id={`${uid}-isolations`}
            checked={showIsolations}
            onCheckedChange={(c) => setShowIsolations(c === true)}
          />
          <Label htmlFor={`${uid}-isolations`} className="font-normal">
            {copy.map.showIsolations} ({lockedRooms.length})
          </Label>
        </div>
        <div className="flex min-h-9 items-center gap-2">
          <Checkbox id={`${uid}-unsafe`} checked={showUnsafe} onCheckedChange={(c) => setShowUnsafe(c === true)} />
          <Label htmlFor={`${uid}-unsafe`} className="font-normal">
            {copy.map.showUnsafeAir} ({unsafeRooms.length})
          </Label>
        </div>
      </div>
      <ul className="mt-2 flex flex-wrap gap-x-5 gap-y-2 text-xs">
        {LEGEND.map(({ verdict, pattern }) => (
          <li key={verdict} className="inline-flex items-center gap-2">
            <span className={`swatch verdict-swatch swatch--${verdict}`} aria-hidden="true" />
            {verdictLabel(verdict)}
            {pattern !== undefined && <span className="text-muted-foreground"> ({pattern})</span>}
          </li>
        ))}
        <li className="inline-flex items-center gap-2">
          <span className="swatch swatch--permit" aria-hidden="true" />
          {copy.map.legendPermit}
        </li>
        <li className="inline-flex items-center gap-2">
          <span className="swatch swatch--area" aria-hidden="true" />
          {copy.map.legendArea}
        </li>
        <li className="inline-flex items-center gap-2">
          <span className="swatch swatch--lockout" aria-hidden="true" />
          {copy.map.legendLockout}
        </li>
        <li className="inline-flex items-center gap-2">
          <span className="swatch swatch--unsafe" aria-hidden="true" />
          {copy.map.legendUnsafeAir}
        </li>
      </ul>
    </div>
  );
}

/**
 * The cutaway 3D view. Without WebGL it throws, so the screen's error
 * boundary shows its fallback text instead of a blank canvas.
 */
export default function Scene3D(props: MapViewProps) {
  if (!hasWebGL()) throw new Error("WebGL is not available");
  return <Cutaway {...props} />;
}
