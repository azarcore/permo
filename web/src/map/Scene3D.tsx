// The 3D view, as a cutaway model (lazily loaded: with shapes.ts, the only
// module that pulls in three.js and react-three-fiber). Each level is a
// slab, pulled apart from the next by LEVEL_GAP_M; rooms are solid volumes
// in their verdict's fill, pattern and edge style (colour is never the only
// signal; a room with no current verdict is grey "not current"); work under
// a permit is a dark block and closed areas have dashed edges.
// No workers, fonts or network assets (strict CSP): level names and datums
// are an HTML overlay placed by projecting points through the camera.

import { Canvas, useFrame, useThree, type ThreeEvent } from "@react-three/fiber";
import { useEffect, useMemo, useRef, useState, type RefObject } from "react";
import {
  Box3,
  CanvasTexture,
  Color,
  DoubleSide,
  EdgesGeometry,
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

import type { Shape } from "../api/events";
import { copy } from "../copy";
import { shownVerdict, verdictLabel, type VerdictShown } from "../verdict/Verdict";
import { explodedOffsets, footprint, offsetForVolume } from "./cutaway";
import { bounds3, datumLabel, planSheets, zOnSheet, type PlanSheet } from "./plan";
import { applyWorldUVs, shapeToGeometry, VERDICT_STYLES, type FillPattern } from "./shapes";
import type { MapViewProps } from "./view";

/** Metres per tile of a fill pattern. */
const PATTERN_TILE_M = 2;
/** Pointer travel (px) above which a press is a drag, not a click. */
const CLICK_SLOP_PX = 5;
const EDGE_THRESHOLD_DEG = 30;
const SLAB_M = 0.15;
/** A room that holds others is a thin plate at its floor, so they show. */
const PLATE_M = 0.05;
const ROOM_OPACITY = 0.9;
const SELECTED_WIDTH_PX = 3;
/** Draw order among see-through things: rooms, then permits, then the selection. */
const ORDER_PERMIT = 2;
const ORDER_SELECTION = 3;

const VERDICTS = ["green", "conditional", "red", "unknown"] as const;

interface Palette {
  paper: string;
  sheet: string;
  ink: string;
  ink2: string;
  line: string;
  draw: string;
  fill: Record<VerdictShown, string>;
  edge: Record<VerdictShown, string>;
}

/** Fallbacks: the token values, should the stylesheet not be loaded. */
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
    fill: per((s) => s.fill),
    edge: per((s) => s.line),
  };
}

/** The theme's colours, re-read when the colour scheme changes. */
function usePalette(): Palette {
  const [palette, setPalette] = useState(readPalette);
  useEffect(() => {
    const media = window.matchMedia("(prefers-color-scheme: dark)");
    const update = () => setPalette(readPalette());
    media.addEventListener("change", update);
    return () => media.removeEventListener("change", update);
  }, []);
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
function WideEdges({ edges, colour }: { edges: readonly EdgesGeometry[]; colour: string }) {
  const size = useThree((s) => s.size);
  const lines = useMemo(
    () =>
      edges.map((e) => {
        const line = new LineSegments2(
          new LineSegmentsGeometry().fromEdgesGeometry(e),
          new LineMaterial({ color: new Color(colour), linewidth: SELECTED_WIDTH_PX }),
        );
        line.renderOrder = ORDER_SELECTION;
        return line;
      }),
    [edges, colour],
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

function clickTo(id: string, onSelect: (space: string) => void) {
  return (e: ThreeEvent<MouseEvent>) => {
    if (e.delta > CLICK_SLOP_PX) return;
    e.stopPropagation();
    onSelect(id);
  };
}

/** A room: a solid volume, or a plate when it holds other rooms. */
function Room({
  id,
  shape,
  verdict,
  container,
  selected,
  palette,
  fills,
  onSelect,
}: {
  id: string;
  shape: Shape;
  verdict: VerdictShown;
  container: boolean;
  selected: boolean;
  palette: Palette;
  fills: Fills;
  onSelect(space: string): void;
}) {
  const solid = useMemo(() => {
    if (!container) return shape;
    const b = bounds3(shape);
    return footprint(shape, b.min[2], b.min[2] + PLATE_M);
  }, [shape, container]);
  const body = useShapeGeometry(solid, true);
  const outline = useShapeGeometry(shape, false);
  const style = VERDICT_STYLES[verdict];
  const map = fills[verdict];
  const edge = palette.edge[verdict];
  const onClick = clickTo(id, onSelect);
  return (
    <group>
      {body.geoms.map((g, i) => (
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
      {outline.edges.map((e, i) => (
        <lineSegments key={`${verdict}-${i}`} geometry={e} ref={measure}>
          {style.edges === "dotted" ? (
            <lineDashedMaterial color={edge} dashSize={0.15} gapSize={0.35} />
          ) : (
            <lineBasicMaterial color={edge} />
          )}
        </lineSegments>
      ))}
      {selected && <WideEdges edges={outline.edges} colour={palette.ink} />}
    </group>
  );
}

/** A level's floor slab under its rooms. */
function Slab({
  sheet,
  selected,
  palette,
  onSelect,
}: {
  sheet: PlanSheet;
  selected: boolean;
  palette: Palette;
  onSelect(space: string): void;
}) {
  const level = sheet.level;
  const shape = useMemo(
    () => (level === null ? null : footprint(level.shape, sheet.zMin - SLAB_M, sheet.zMin)),
    [level, sheet.zMin],
  );
  if (level === null || shape === null) return null;
  return <SlabBody id={level.id} shape={shape} selected={selected} palette={palette} onSelect={onSelect} />;
}

function SlabBody({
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
          <meshLambertMaterial color={palette.sheet} transparent opacity={0.8} depthWrite={false} />
        </mesh>
      ))}
      {edges.map((e, i) => (
        <lineSegments key={i} geometry={e}>
          <lineBasicMaterial color={palette.draw} />
        </lineSegments>
      ))}
      {selected && <WideEdges edges={edges} colour={palette.ink} />}
    </group>
  );
}

/** Work under a permit: a solid dark block, drawn over the rooms it is in. */
function PermitBlock({ shape, palette }: { shape: Shape; palette: Palette }) {
  const { geoms } = useShapeGeometry(shape, false);
  return (
    <group>
      {geoms.map((g, i) => (
        <mesh key={i} geometry={g} renderOrder={ORDER_PERMIT}>
          <meshLambertMaterial color={palette.ink} transparent opacity={1} />
        </mesh>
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
          <lineDashedMaterial color={palette.ink2} dashSize={0.6} gapSize={0.4} />
        </lineSegments>
      ))}
    </group>
  );
}

/** Frames `bounds` and lets the user orbit, pan and zoom around it. */
function CameraRig({ bounds, reset }: { bounds: Box3; reset: number }) {
  const { camera, gl, invalidate, size } = useThree();
  const aspect = size.height > 0 ? size.width / size.height : 1;
  useEffect(() => {
    const center = bounds.isEmpty() ? new Vector3() : bounds.getCenter(new Vector3());
    const radius = bounds.isEmpty() ? 10 : Math.max(bounds.getSize(new Vector3()).length() / 2, 1);
    // Far enough that the bounding sphere fits the narrower field of view.
    const vFov = camera instanceof PerspectiveCamera ? (camera.fov * Math.PI) / 180 : Math.PI / 4;
    const hFov = 2 * Math.atan(Math.tan(vFov / 2) * aspect);
    const distance = (radius / Math.sin(Math.min(vFov, hFov) / 2)) * 1.05;
    const direction = new Vector3(0.6, 0.75, 0.8).normalize();
    camera.position.copy(center).addScaledVector(direction, distance);
    camera.near = distance / 100;
    camera.far = distance * 10;
    camera.updateProjectionMatrix();
    const controls = new OrbitControls(camera, gl.domElement);
    controls.target.copy(center);
    controls.maxDistance = distance * 3;
    controls.update();
    const redraw = () => invalidate();
    controls.addEventListener("change", redraw);
    invalidate();
    return () => {
      controls.removeEventListener("change", redraw);
      controls.dispose();
    };
  }, [bounds, camera, gl, invalidate, aspect, reset]);
  return null;
}

function Ground({ bounds, palette }: { bounds: Box3; palette: Palette }) {
  if (bounds.isEmpty()) return null;
  const center = bounds.getCenter(new Vector3());
  const size = bounds.getSize(new Vector3());
  const span = Math.ceil(Math.max(size.x, size.z) * 1.4);
  const divisions = Math.max(1, Math.round(span / 5));
  return (
    <gridHelper
      key={`${span}-${palette.line}`}
      args={[span, divisions, palette.line, palette.line]}
      position={[center.x, bounds.min.y - 0.01, center.z]}
    />
  );
}

/** A label beside a slab, at a point in three's frame. */
interface Label {
  key: string;
  name: string;
  datum: string | null;
  at: [number, number, number];
}

/** Moves the overlay labels to their projected points on every drawn frame. */
function LabelProjector({
  labels,
  elements,
}: {
  labels: readonly Label[];
  elements: RefObject<Map<string, HTMLElement>>;
}) {
  const point = useMemo(() => new Vector3(), []);
  useFrame(({ camera, size }) => {
    for (const l of labels) {
      const el = elements.current.get(l.key);
      if (el === undefined) continue;
      point.set(...l.at).project(camera);
      const behind = point.z > 1 || point.z < -1;
      el.style.visibility = behind ? "hidden" : "visible";
      const x = ((point.x + 1) / 2) * size.width;
      const y = ((1 - point.y) / 2) * size.height;
      el.style.transform = `translate(${x.toFixed(1)}px, ${y.toFixed(1)}px) translate(-100%, -50%)`;
    }
  });
  return null;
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

function Cutaway({ spaces, level, verdicts, current, selected, onSelect, permits, areas }: MapViewProps) {
  const palette = usePalette();
  const fills = useFills(palette);
  const [showPermits, setShowPermits] = useState(true);
  const [showAreas, setShowAreas] = useState(true);
  const [reset, setReset] = useState(0);
  const labelElements = useRef(new Map<string, HTMLElement>());

  const allSheets = useMemo(() => planSheets(spaces), [spaces]);
  const offsets = useMemo(() => explodedOffsets(allSheets), [allSheets]);
  const sheets = useMemo(
    () => allSheets.filter((s) => level === null || s.level?.id === level),
    [allSheets, level],
  );
  const containers = useMemo(
    () => new Set(spaces.flatMap((s) => (s.parent == null ? [] : [s.parent]))),
    [spaces],
  );
  const onShown = (shape: Shape) => {
    if (level === null) return true;
    const b = bounds3(shape);
    return sheets.some((s) => zOnSheet(s.drawMin, s.drawMax, b.min[2], b.max[2]));
  };
  const shownPermits = permits.filter((p) => onShown(p.volume));
  const shownAreas = areas.filter((a) => onShown(a.volume));

  const boundsNow = new Box3();
  for (const sheet of sheets) {
    const dz = sheet.level === null ? 0 : (offsets.get(sheet.level.id) ?? 0);
    if (sheet.level !== null) addBounds(boundsNow, footprint(sheet.level.shape, sheet.zMin - SLAB_M, sheet.zMax), dz);
    for (const r of sheet.rooms) addBounds(boundsNow, r.space.shape, offsets.get(r.space.id) ?? 0);
  }
  // The camera is framed again only when the bounds really change.
  const boundsKey = boundsNow.isEmpty() ? "" : [...boundsNow.min.toArray(), ...boundsNow.max.toArray()].join(",");
  const bounds = useMemo(() => {
    const n = boundsKey === "" ? [] : boundsKey.split(",").map(Number);
    const [x0 = 0, y0 = 0, z0 = 0, x1 = 0, y1 = 0, z1 = 0] = n;
    return n.length === 6 ? new Box3(new Vector3(x0, y0, z0), new Vector3(x1, y1, z1)) : new Box3();
  }, [boundsKey]);

  const labels: Label[] = sheets.map((sheet) => {
    const dz = sheet.level === null ? 0 : (offsets.get(sheet.level.id) ?? 0);
    const b =
      sheet.level !== null
        ? bounds3(sheet.level.shape)
        : sheet.rooms.map((r) => bounds3(r.space.shape)).reduce((a, c) => ({
            min: [Math.min(a.min[0], c.min[0]), Math.min(a.min[1], c.min[1]), Math.min(a.min[2], c.min[2])],
            max: [Math.max(a.max[0], c.max[0]), Math.max(a.max[1], c.max[1]), Math.max(a.max[2], c.max[2])],
          }));
    return {
      key: sheet.level?.id ?? "other",
      name: sheet.level?.name ?? copy.map.other,
      datum: sheet.level === null ? null : datumLabel(sheet.zMin),
      // The slab's near left corner (server min x, min y), at its floor.
      at: [b.min[0], sheet.zMin + dz, -b.min[1]],
    };
  });

  return (
    <div className="scene">
      <div className="scene__stage">
        <div className="scene__canvas" aria-hidden="true">
          <Canvas frameloop="demand" flat dpr={[1, 2]} camera={{ fov: 40 }}>
            <color attach="background" args={[palette.paper]} />
            <ambientLight intensity={2.2} />
            <directionalLight position={[1, 2, 1.5]} intensity={1} />
            <CameraRig bounds={bounds} reset={reset} />
            <Ground bounds={bounds} palette={palette} />
            <LabelProjector labels={labels} elements={labelElements} />
            {sheets.map((sheet) => {
              const dz = sheet.level === null ? 0 : (offsets.get(sheet.level.id) ?? 0);
              return (
                <group key={sheet.level?.id ?? "other"} position={[0, dz, 0]}>
                  <Slab
                    sheet={sheet}
                    selected={sheet.level !== null && selected === sheet.level.id}
                    palette={palette}
                    onSelect={onSelect}
                  />
                  {sheet.rooms.map((r) => (
                    <Room
                      key={r.space.id}
                      id={r.space.id}
                      shape={r.space.shape}
                      verdict={shownVerdict(verdicts.get(r.space.id), current)}
                      container={containers.has(r.space.id)}
                      selected={selected === r.space.id}
                      palette={palette}
                      fills={fills}
                      onSelect={onSelect}
                    />
                  ))}
                </group>
              );
            })}
            {showPermits &&
              shownPermits.map((p) => (
                <group key={`p-${p.id}`} position={[0, offsetForVolume(p.volume, allSheets, offsets), 0]}>
                  <PermitBlock shape={p.volume} palette={palette} />
                </group>
              ))}
            {showAreas &&
              shownAreas.map((a) => (
                <group key={`a-${a.area}`} position={[0, offsetForVolume(a.volume, allSheets, offsets), 0]}>
                  <AreaOutline shape={a.volume} palette={palette} />
                </group>
              ))}
          </Canvas>
        </div>
        <div className="scene__labels" aria-hidden="true">
          {labels.map((l) => (
            <div
              key={l.key}
              className="scene__label"
              ref={(el) => {
                if (el === null) labelElements.current.delete(l.key);
                else labelElements.current.set(l.key, el);
              }}
            >
              <span className="scene__level">{l.name}</span>
              {l.datum !== null && <span className="scene__datum">{l.datum}</span>}
            </div>
          ))}
        </div>
        <button type="button" className="button scene__reset" onClick={() => setReset((n) => n + 1)}>
          {copy.map.resetView}
        </button>
      </div>
      <p className="muted small scene__hint">{copy.map.view3dHint}</p>
      <div className="scene__tools">
        <label className="check">
          <input type="checkbox" checked={showPermits} onChange={(e) => setShowPermits(e.target.checked)} />
          {copy.map.showPermits} ({shownPermits.length})
        </label>
        <label className="check">
          <input type="checkbox" checked={showAreas} onChange={(e) => setShowAreas(e.target.checked)} />
          {copy.map.showAreas} ({shownAreas.length})
        </label>
      </div>
      <ul className="scene__legend small">
        {LEGEND.map(({ verdict, pattern }) => (
          <li key={verdict}>
            <span className={`swatch verdict-swatch swatch--${verdict}`} aria-hidden="true" />
            {verdictLabel(verdict)}
            {pattern !== undefined && <span className="muted"> ({pattern})</span>}
          </li>
        ))}
        <li>
          <span className="swatch swatch--permit" aria-hidden="true" />
          {copy.map.legendPermit}
        </li>
        <li>
          <span className="swatch swatch--area" aria-hidden="true" />
          {copy.map.legendArea}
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
