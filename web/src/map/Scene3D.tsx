// The 3D view (lazily loaded: the only module that pulls in three.js and
// react-three-fiber). Spaces are translucent volumes coloured by the
// server's verdict, each verdict with its own fill pattern and edge style so
// colour is never the only signal; spaces that contain others are drawn as
// edges only. Permit volumes and closed areas are outlines, toggleable.
// No workers, fonts or network assets (strict CSP): labels live in the
// HTML list beside the view.

import { Canvas, useThree, type ThreeEvent } from "@react-three/fiber";
import { useEffect, useMemo, useState } from "react";
import {
  CanvasTexture,
  DoubleSide,
  EdgesGeometry,
  PerspectiveCamera,
  RepeatWrapping,
  Vector3,
  type Box3,
  type BufferGeometry,
  type LineSegments,
} from "three";
import { OrbitControls } from "three/examples/jsm/controls/OrbitControls.js";

import type { Shape } from "../api/events";
import type { AreaView, PermitView, SpaceView, Verdict as VerdictValue } from "../api/queries";
import { copy } from "../copy";
import { shownVerdict, verdictLabel, type VerdictShown } from "../verdict/Verdict";
import { applyWorldUVs, boundsOf, shapeToGeometry, VERDICT_STYLES, type FillPattern } from "./shapes";

export interface Scene3DProps {
  spaces: readonly SpaceView[];
  /** Ids of the spaces to draw (the level filter). */
  visible: ReadonlySet<string>;
  verdicts: ReadonlyMap<string, VerdictValue>;
  /** False: every space is grey "not current". */
  current: boolean;
  selected: string | null;
  onSelect(space: string): void;
  permits: readonly PermitView[];
  areas: readonly AreaView[];
}

/** Metres per tile of a fill pattern. */
const PATTERN_TILE_M = 3;
/** Pointer travel (px) above which a press is a drag, not a click. */
const CLICK_SLOP_PX = 5;
const EDGE_THRESHOLD_DEG = 30;

interface Palette {
  green: string;
  conditional: string;
  red: string;
  unknown: string;
  text: string;
  accent: string;
  grid: string;
  background: string;
}

function readPalette(): Palette {
  const css = getComputedStyle(document.documentElement);
  const v = (name: string, fallback: string) => css.getPropertyValue(name).trim() || fallback;
  return {
    green: v("--verdict-green", "#1e7b34"),
    conditional: v("--verdict-amber", "#a1520a"),
    red: v("--verdict-red", "#b42318"),
    unknown: v("--verdict-unknown", "#646b75"),
    text: v("--text", "#16191d"),
    accent: v("--accent", "#2b5d8a"),
    grid: v("--border", "#c4cad3"),
    background: v("--surface-2", "#e9ecf0"),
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

type Patterned = Exclude<FillPattern, "plain">;

/** A white, tileable fill pattern (tinted by the material colour). */
function makePattern(kind: Patterned): CanvasTexture {
  const size = 64;
  const canvas = document.createElement("canvas");
  canvas.width = size;
  canvas.height = size;
  const ctx = canvas.getContext("2d");
  if (ctx !== null) {
    // Dots sit on a fainter base: "not current" reads as nearly hollow.
    ctx.fillStyle = kind === "dots" ? "rgba(255, 255, 255, 0.1)" : "rgba(255, 255, 255, 0.3)";
    ctx.fillRect(0, 0, size, size);
    ctx.fillStyle = "#ffffff";
    ctx.strokeStyle = "#ffffff";
    ctx.lineWidth = 7;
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
        ctx.arc(x, y, 6, 0, 2 * Math.PI);
        ctx.fill();
      }
    } else {
      diagonal(false);
      if (kind === "hatch") diagonal(true);
    }
  }
  const texture = new CanvasTexture(canvas);
  texture.wrapS = RepeatWrapping;
  texture.wrapT = RepeatWrapping;
  return texture;
}

type Patterns = Record<Patterned, CanvasTexture>;

function usePatterns(): Patterns {
  const patterns = useMemo<Patterns>(
    () => ({ stripes: makePattern("stripes"), hatch: makePattern("hatch"), dots: makePattern("dots") }),
    [],
  );
  useEffect(
    () => () => {
      for (const t of Object.values(patterns)) t.dispose();
    },
    [patterns],
  );
  return patterns;
}

function colourOf(v: VerdictShown, p: Palette): string {
  return v === "green" ? p.green : v === "conditional" ? p.conditional : v === "red" ? p.red : p.unknown;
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

function SpaceVolume({
  space,
  verdict,
  filled,
  selected,
  palette,
  patterns,
  onSelect,
}: {
  space: SpaceView;
  verdict: VerdictShown;
  /** False for spaces that contain others: edges only. */
  filled: boolean;
  selected: boolean;
  palette: Palette;
  patterns: Patterns;
  onSelect(space: string): void;
}) {
  const { geoms, edges } = useShapeGeometry(space.shape, filled);
  const colour = colourOf(verdict, palette);
  const style = VERDICT_STYLES[verdict];
  const map = style.pattern === "plain" ? null : patterns[style.pattern];
  const onClick = (e: ThreeEvent<MouseEvent>) => {
    if (e.delta > CLICK_SLOP_PX) return;
    e.stopPropagation();
    onSelect(space.id);
  };
  return (
    <group>
      {filled &&
        geoms.map((g, i) => (
          <mesh key={i} geometry={g} onClick={onClick}>
            <meshLambertMaterial
              // A new material when the pattern changes (a map cannot be added in place).
              key={verdict}
              color={colour}
              map={map}
              transparent
              opacity={selected ? 0.85 : map === null ? 0.35 : 0.75}
              depthWrite={false}
              side={DoubleSide}
            />
          </mesh>
        ))}
      {edges.map((e, i) => (
        <lineSegments key={`${verdict}-${i}`} geometry={e} ref={measure}>
          {style.edges === "dashed" ? (
            <lineDashedMaterial color={selected ? palette.text : colour} dashSize={0.6} gapSize={0.4} />
          ) : (
            <lineBasicMaterial color={selected ? palette.text : colour} />
          )}
        </lineSegments>
      ))}
    </group>
  );
}

function Outline({ shape, colour, dashed }: { shape: Shape; colour: string; dashed: boolean }) {
  const { edges } = useShapeGeometry(shape, false);
  return (
    <group>
      {edges.map((e, i) => (
        <lineSegments key={i} geometry={e} ref={measure}>
          {dashed ? (
            <lineDashedMaterial color={colour} dashSize={1} gapSize={0.6} />
          ) : (
            <lineBasicMaterial color={colour} />
          )}
        </lineSegments>
      ))}
    </group>
  );
}

/** Frames `bounds` and lets the user orbit, pan and zoom around it. */
function CameraRig({ bounds }: { bounds: Box3 }) {
  const { camera, gl, invalidate, size } = useThree();
  const aspect = size.height > 0 ? size.width / size.height : 1;
  useEffect(() => {
    const center = bounds.isEmpty() ? new Vector3() : bounds.getCenter(new Vector3());
    const radius = bounds.isEmpty() ? 10 : Math.max(bounds.getSize(new Vector3()).length() / 2, 1);
    // Far enough that the bounding sphere fits the narrower field of view.
    const vFov = camera instanceof PerspectiveCamera ? (camera.fov * Math.PI) / 180 : Math.PI / 4;
    const hFov = 2 * Math.atan(Math.tan(vFov / 2) * aspect);
    const distance = (radius / Math.sin(Math.min(vFov, hFov) / 2)) * 1.05;
    const direction = new Vector3(0.55, 0.6, 0.75).normalize();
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
  }, [bounds, camera, gl, invalidate, aspect]);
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
      key={`${span}-${palette.grid}`}
      args={[span, divisions, palette.grid, palette.grid]}
      position={[center.x, bounds.min.y, center.z]}
    />
  );
}

function boundsOfShapes(shapes: readonly Shape[]): Box3 {
  const geoms: BufferGeometry[] = shapes.flatMap((s) => shapeToGeometry(s));
  const out = boundsOf(geoms);
  for (const g of geoms) g.dispose();
  return out;
}

const LEGEND: { verdict: VerdictShown; pattern?: string }[] = [
  { verdict: "green" },
  { verdict: "conditional", pattern: copy.map.patternConditional },
  { verdict: "red", pattern: copy.map.patternRed },
  { verdict: "unknown", pattern: copy.map.patternUnknown },
];

export default function Scene3D({
  spaces,
  visible,
  verdicts,
  current,
  selected,
  onSelect,
  permits,
  areas,
}: Scene3DProps) {
  const palette = usePalette();
  const patterns = usePatterns();
  const [showPermits, setShowPermits] = useState(true);
  const [showAreas, setShowAreas] = useState(true);

  const shown = useMemo(() => spaces.filter((s) => visible.has(s.id)), [spaces, visible]);
  const containers = useMemo(
    () => new Set(spaces.flatMap((s) => (s.parent == null ? [] : [s.parent]))),
    [spaces],
  );
  const bounds = useMemo(() => boundsOfShapes(shown.map((s) => s.shape)), [shown]);

  return (
    <div className="scene">
      <div className="scene__canvas" aria-hidden="true">
        <Canvas frameloop="demand" flat dpr={[1, 2]} camera={{ fov: 45 }}>
          <color attach="background" args={[palette.background]} />
          <ambientLight intensity={1.8} />
          <directionalLight position={[1, 2, 1.5]} intensity={1.2} />
          <CameraRig bounds={bounds} />
          <Ground bounds={bounds} palette={palette} />
          {shown.map((s) => (
            <SpaceVolume
              key={s.id}
              space={s}
              verdict={shownVerdict(verdicts.get(s.id), current)}
              filled={!containers.has(s.id)}
              selected={selected === s.id}
              palette={palette}
              patterns={patterns}
              onSelect={onSelect}
            />
          ))}
          {showPermits &&
            permits.map((p) => <Outline key={`p-${p.id}`} shape={p.volume} colour={palette.accent} dashed={false} />)}
          {showAreas &&
            areas.map((a) => <Outline key={`a-${a.area}`} shape={a.volume} colour={palette.text} dashed />)}
        </Canvas>
      </div>
      <p className="muted small scene__hint">{copy.map.view3dHint}</p>
      <div className="scene__tools">
        <label className="check">
          <input type="checkbox" checked={showPermits} onChange={(e) => setShowPermits(e.target.checked)} />
          {copy.map.showPermits} ({permits.length})
        </label>
        <label className="check">
          <input type="checkbox" checked={showAreas} onChange={(e) => setShowAreas(e.target.checked)} />
          {copy.map.showAreas} ({areas.length})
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
