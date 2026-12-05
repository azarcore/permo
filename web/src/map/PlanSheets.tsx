// The floor plans: one drawing sheet per level, stacked, drawn to one scale.
// Every room is a button coloured by its verdict, always with a pattern or
// outline as well (never colour alone). A room without a decision, or any
// room while the data is not current, is grey "Not current". A room served
// by a locked-out system carries a padlock and a grey ink hatch on top of
// its verdict (not a verdict colour), behind the "Show isolations" toggle; a
// room whose air is unsafe carries a gas symbol and wavy ink lines likewise,
// behind "Show unsafe air".

import { useEffect, useId, useMemo, useRef, useState, type KeyboardEvent } from "react";

import { Button } from "@/components/ui/button";
import { Checkbox } from "@/components/ui/checkbox";
import { Label } from "@/components/ui/label";

import { copy } from "../copy";
import { shownVerdict, verdictLabel, type VerdictShown } from "../verdict/Verdict";
import {
  bounds3,
  datumLabel,
  parentIds,
  partsBounds,
  planSheets,
  projectShape,
  scaleBarMetres,
  spansLevels,
  withRooms,
  zOnSheet,
  type PlanPart,
  type PlanSheet,
} from "./plan";
import { groupByLevel } from "./SpaceList";
import type { MapViewProps } from "./view";

/** Width used when the container cannot be measured (jsdom). */
const FALLBACK_WIDTH = 720;
/** The level name and datum column beside each sheet, including its gap. */
const GUTTER = 104;
const MARGIN_M = 0.5;
const LABEL_MIN_W = 90;
const LABEL_MIN_H = 34;

type Box = [number, number, number, number];

function useWidth(ref: { current: HTMLElement | null }): number {
  const [width, setWidth] = useState(FALLBACK_WIDTH);
  useEffect(() => {
    const el = ref.current;
    if (el === null || typeof ResizeObserver === "undefined") return;
    const measure = (w: number) => {
      if (w > 0) setWidth(w);
    };
    measure(el.clientWidth);
    const ro = new ResizeObserver((entries) => {
      const w = entries[0]?.contentRect.width;
      if (w !== undefined) measure(w);
    });
    ro.observe(el);
    return () => ro.disconnect();
  }, [ref]);
  return width;
}

/** Plan y grows downward: y = -model y. */
function Part({ part, className, fill }: { part: PlanPart; className: string; fill?: string }) {
  if (part.kind === "rect") {
    return <rect className={className} fill={fill} x={part.x} y={-(part.y + part.h)} width={part.w} height={part.h} />;
  }
  if (part.kind === "circle") {
    return <circle className={className} fill={fill} cx={part.cx} cy={-part.cy} r={part.r} />;
  }
  return <polygon className={className} fill={fill} points={part.points.map(([x, y]) => `${x},${-y}`).join(" ")} />;
}

function sheetBox(sheet: PlanSheet): Box {
  const own = partsBounds(sheet.outline);
  const b = Number.isFinite(own[0]) ? own : partsBounds(sheet.rooms.flatMap((r) => r.parts));
  return Number.isFinite(b[0]) ? b : [0, 0, 10, 10];
}

const ICONS: Record<VerdictShown, string> = { green: "✓", conditional: "!", red: "✕", unknown: "?" };

/** The padlock, in screen pixels around (0, 0): a shackle over a body. */
export function Padlock({ className }: { className: string }) {
  return (
    <g className={className}>
      <path className="plan__padlock-shackle" d="M-4 -1 V-5 A4 4 0 0 1 4 -5 V-1" />
      <rect className="plan__padlock-body" x={-6.5} y={-1} width={13} height={10} rx={2} />
      <circle className="plan__padlock-hole" cx={0} cy={4} r={1.5} />
    </g>
  );
}

/** The gas symbol, in screen pixels around (0, 0): three wavy lines in a disc. */
export function GasSymbol({ className }: { className: string }) {
  return (
    <g className={className}>
      <circle className="plan__gas-disc" r={8.5} />
      <path className="plan__gas-waves" d="M-5 -3.5q1.25 -1.5 2.5 0t2.5 0t2.5 0t2.5 0M-5 0q1.25 -1.5 2.5 0t2.5 0t2.5 0t2.5 0M-5 3.5q1.25 -1.5 2.5 0t2.5 0t2.5 0t2.5 0" />
    </g>
  );
}

/** The level's name as a button (the level is the sheet's frame) with its verdict chip. */
function LevelTitle({
  id,
  name,
  shown,
  selected,
  onSelect,
}: {
  id: string;
  name: string;
  shown: VerdictShown;
  selected: boolean;
  onSelect(space: string): void;
}) {
  return (
    <>
      <Button
        variant="ghost"
        aria-pressed={selected}
        onClick={() => onSelect(id)}
        className="-ml-2 h-auto justify-start rounded-xl px-2 py-1 text-left font-extrabold tracking-[-0.01em] whitespace-normal text-foreground underline decoration-border underline-offset-4 aria-pressed:bg-accent aria-pressed:text-accent-foreground aria-pressed:no-underline aria-pressed:ring-2 aria-pressed:ring-foreground"
      >
        {name}
      </Button>
      <span className={`plan__chip room--${shown}`}>
        <span aria-hidden="true">{ICONS[shown]} </span>
        {verdictLabel(shown)}
      </span>
    </>
  );
}

export function PlanSheets({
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
  const rootRef = useRef<HTMLDivElement>(null);
  const width = useWidth(rootRef);
  const uid = useId().replace(/[^a-zA-Z0-9_-]/g, "");
  const stripe = `${uid}-stripe`;
  const hatch = `${uid}-hatch`;
  const lockHatch = `${uid}-lock`;
  const gasWaves = `${uid}-gas`;
  const [showUnsafe, setShowUnsafe] = useState(true);
  const [showIsolations, setShowIsolations] = useState(true);

  // As in the 3D view: a space on no level that spans several levels (a
  // building) is not drawn (the list and the answer panel still have it), and
  // a space that holds others is an outline only. A sheet with nothing to draw
  // is left out.
  const parents = useMemo(() => parentIds(spaces), [spaces]);
  const sheets = useMemo(() => {
    const all = planSheets(spaces);
    return all
      .filter((s) => level === null || s.level?.id === level)
      .map((s) =>
        withRooms(
          s,
          s.rooms.filter((r) => !(s.level === null && spansLevels(r.space.shape, all))),
        ),
      )
      .filter((s) => s.level !== null || s.rooms.length > 0);
  }, [spaces, level]);
  const boxes = sheets.map(sheetBox);
  const widthsM = boxes.map((b) => b[2] - b[0] + 2 * MARGIN_M);
  const widestM = Math.max(1, ...widthsM);
  const scale = Math.max(1, width - GUTTER) / widestM; // px per metre

  // Keyboard order: the list's (levels in model order, rooms in model order).
  const shown = new Set(
    sheets.flatMap((s) => s.rooms.filter((r) => !parents.has(r.space.id)).map((r) => r.space.id)),
  );
  const order = groupByLevel(spaces)
    .flatMap((g) => g.spaces)
    .filter((s) => shown.has(s.id))
    .map((s) => s.id);
  const tabStop = selected !== null && order.includes(selected) ? selected : order[0];

  const onKeyDown = (e: KeyboardEvent<SVGGElement>, id: string) => {
    if (e.key === "Enter" || e.key === " ") {
      e.preventDefault();
      onSelect(id);
      return;
    }
    const i = order.indexOf(id);
    let next: number;
    if (e.key === "ArrowDown" || e.key === "ArrowRight") next = Math.min(i + 1, order.length - 1);
    else if (e.key === "ArrowUp" || e.key === "ArrowLeft") next = Math.max(i - 1, 0);
    else if (e.key === "Home") next = 0;
    else if (e.key === "End") next = order.length - 1;
    else return;
    e.preventDefault();
    const target = order[next];
    for (const g of rootRef.current?.querySelectorAll<SVGGElement>("g[data-space]") ?? []) {
      if (g.dataset.space === target) g.focus();
    }
  };

  const volumes = useMemo(
    () => [
      ...permits.map((p) => ({ id: p.id, kind: "volume" as const, parts: projectShape(p.volume), b: bounds3(p.volume) })),
      ...areas.map((a) => ({ id: a.area, kind: "area" as const, parts: projectShape(a.volume), b: bounds3(a.volume) })),
    ],
    [permits, areas],
  );

  const barM = scaleBarMetres(widestM);
  // Locked-out rooms drawn on these sheets (containers are outlines only).
  const lockedDrawn = sheets.flatMap((s) =>
    s.rooms.filter((r) => !parents.has(r.space.id) && lockedOut?.has(r.space.id) === true).map((r) => r.space.id),
  );
  const isLocked = (id: string) => showIsolations && lockedOut?.has(id) === true;
  // Unsafe air drawn on these sheets (leaf rooms only, as the server lists them).
  const unsafeDrawn = sheets.flatMap((s) =>
    s.rooms.filter((r) => !parents.has(r.space.id) && unsafeAir?.has(r.space.id) === true).map((r) => r.space.id),
  );
  const isUnsafe = (id: string) => showUnsafe && unsafeAir?.has(id) === true;

  return (
    <div className="plan" ref={rootRef}>
      <svg className="plan__defs" width="0" height="0" aria-hidden="true" focusable="false">
        <defs>
          {/* Patterns are drawn in screen pixels: the sheet is in metres, so the
              pattern space is scaled by 1/scale (about 8 px between lines). */}
          <pattern
            id={stripe}
            width="8"
            height="8"
            patternUnits="userSpaceOnUse"
            patternTransform={`scale(${1 / scale}) rotate(45)`}
          >
            <rect width="8" height="8" style={{ fill: "var(--ctl-bg)" }} />
            <line x1="0" y1="0" x2="0" y2="8" strokeWidth="2" style={{ stroke: "var(--ctl)" }} />
          </pattern>
          <pattern
            id={hatch}
            width="8"
            height="8"
            patternUnits="userSpaceOnUse"
            patternTransform={`scale(${1 / scale}) rotate(45)`}
          >
            <rect width="8" height="8" style={{ fill: "var(--no-bg)" }} />
            <path d="M0 0L0 8M0 0L8 0" strokeWidth="1" style={{ stroke: "var(--no)" }} />
          </pattern>
          {/* Locked out: an ink hatch over the room's own fill (not a verdict colour). */}
          <pattern
            id={lockHatch}
            width="6"
            height="6"
            patternUnits="userSpaceOnUse"
            patternTransform={`scale(${1 / scale}) rotate(-45)`}
          >
            <line x1="0" y1="0" x2="0" y2="6" strokeWidth="1.5" style={{ stroke: "var(--ink-2)" }} />
          </pattern>
          {/* Unsafe air: wavy ink lines over the room's own fill (not a verdict colour). */}
          <pattern id={gasWaves} width="12" height="7" patternUnits="userSpaceOnUse" patternTransform={`scale(${1 / scale})`}>
            <path d="M0 3.5Q3 0.5 6 3.5T12 3.5" fill="none" strokeWidth="1.25" style={{ stroke: "var(--ink-2)" }} />
          </pattern>
        </defs>
      </svg>
      {sheets.map((sheet, si) => {
        const [minX, , , maxY] = boxes[si] ?? [0, 0, 10, 10];
        const wM = widthsM[si] ?? widestM;
        const hM = (boxes[si]?.[3] ?? 10) - (boxes[si]?.[1] ?? 0) + 2 * MARGIN_M;
        const name = sheet.level?.name ?? copy.map.other;
        return (
          <div className="plan__sheet" key={sheet.level?.id ?? "other"}>
            <div className="plan__head">
              {sheet.level === null ? (
                <span className="plan__level">{name}</span>
              ) : (
                <LevelTitle
                  id={sheet.level.id}
                  name={name}
                  shown={shownVerdict(verdicts.get(sheet.level.id), current)}
                  selected={selected === sheet.level.id}
                  onSelect={onSelect}
                />
              )}
              {sheet.level !== null && <span className="plan__datum">{datumLabel(sheet.zMin)}</span>}
            </div>
            <svg
              role="group"
              aria-label={copy.plan.sheetLabel(name)}
              className="rounded-xl border-hairline"
              viewBox={`${minX - MARGIN_M} ${-maxY - MARGIN_M} ${wM} ${hM}`}
              width={wM * scale}
              height={hM * scale}
            >
              {sheet.outline.map((p, i) => (
                <Part key={i} part={p} className="plan__outline" />
              ))}
              {sheet.rooms.map((room) => {
                const id = room.space.id;
                if (parents.has(id)) {
                  return (
                    <g key={id} className="room room--container" aria-hidden="true">
                      {room.parts.map((p, i) => (
                        <Part key={i} part={p} className="room__shape" fill="none" />
                      ))}
                    </g>
                  );
                }
                const v: VerdictShown = shownVerdict(verdicts.get(id), current);
                const fill = v === "conditional" ? `url(#${stripe})` : v === "red" ? `url(#${hatch})` : undefined;
                return (
                  <g
                    key={id}
                    role="button"
                    tabIndex={id === tabStop ? 0 : -1}
                    aria-pressed={selected === id}
                    aria-label={copy.plan.roomLabel(room.space.name, verdictLabel(v), isLocked(id), isUnsafe(id))}
                    className={`room room--${v}${selected === id ? " room--selected" : ""}`}
                    data-space={id}
                    onClick={() => onSelect(id)}
                    onKeyDown={(e) => onKeyDown(e, id)}
                  >
                    {room.parts.map((p, i) => (
                      <Part key={i} part={p} className="room__shape" fill={fill} />
                    ))}
                  </g>
                );
              })}
              {/* Drawn beside the room buttons, not in them: the printed words are
                  shorter than a button's name ("No" for "Not allowed"). */}
              <g aria-hidden="true">
                {sheet.rooms.map((room) => {
                  if (parents.has(room.space.id)) return null;
                  const [x0, y0, x1, y1] = partsBounds(room.parts);
                  if ((x1 - x0) * scale < LABEL_MIN_W || (y1 - y0) * scale < LABEL_MIN_H) return null;
                  const v: VerdictShown = shownVerdict(verdicts.get(room.space.id), current);
                  return (
                    <g
                      key={room.space.id}
                      className="room__label"
                      transform={`translate(${(x0 + x1) / 2} ${-(y0 + y1) / 2}) scale(${1 / scale})`}
                    >
                      <text x={0} y={-2} textAnchor="middle" className="room__name">
                        {room.space.name}
                      </text>
                      <text x={0} y={14} textAnchor="middle" className="room__verdict">
                        {copy.plan.verdictWord[v]}
                      </text>
                    </g>
                  );
                })}
              </g>
              {/* Locked out: over the room, never instead of its verdict; clicks pass through. */}
              {sheet.rooms
                .filter((room) => !parents.has(room.space.id) && isLocked(room.space.id))
                .map((room) => {
                  const [, , x1, y1] = partsBounds(room.parts);
                  return (
                    <g key={`lock-${room.space.id}`} className="plan__lockout" data-space={room.space.id} aria-hidden="true">
                      {room.parts.map((p, i) => (
                        <Part key={i} part={p} className="plan__lockout-shape" fill={`url(#${lockHatch})`} />
                      ))}
                      <g transform={`translate(${x1} ${-y1}) scale(${1 / scale}) translate(-12 14)`}>
                        <Padlock className="plan__padlock" />
                      </g>
                    </g>
                  );
                })}
              {/* Unsafe air: over the room, never instead of its verdict; clicks pass through. */}
              {sheet.rooms
                .filter((room) => !parents.has(room.space.id) && isUnsafe(room.space.id))
                .map((room) => {
                  const [x0, , , y1] = partsBounds(room.parts);
                  return (
                    <g key={`gas-${room.space.id}`} className="plan__unsafe" data-space={room.space.id} aria-hidden="true">
                      {room.parts.map((p, i) => (
                        <Part key={i} part={p} className="plan__unsafe-shape" fill={`url(#${gasWaves})`} />
                      ))}
                      <g transform={`translate(${x0} ${-y1}) scale(${1 / scale}) translate(13 13)`}>
                        <GasSymbol className="plan__gas" />
                      </g>
                    </g>
                  );
                })}
              {sheet.rooms
                .filter((room) => room.space.id === selected)
                .map((room) => (
                  <g key={`sel-${room.space.id}`} className="plan__selection" aria-hidden="true">
                    {room.parts.map((p, i) => (
                      <Part key={i} part={p} className="plan__selection-shape" fill="none" />
                    ))}
                  </g>
                ))}
              {volumes
                .filter((v) => zOnSheet(sheet.drawMin, sheet.drawMax, v.b.min[2], v.b.max[2]))
                .map((v) => {
                  const [x0, , x1, y1] = partsBounds(v.parts);
                  return (
                    <g key={`${v.kind}-${v.id}`} className={`plan__${v.kind}`}>
                      {v.parts.map((p, i) => (
                        <Part key={i} part={p} className="plan__outline" fill="none" />
                      ))}
                      <g transform={`translate(${(x0 + x1) / 2} ${-y1}) scale(${1 / scale})`}>
                        <text x={0} y={-4} textAnchor="middle" className="plan__id">
                          {v.id}
                        </text>
                      </g>
                    </g>
                  );
                })}
            </svg>
          </div>
        );
      })}
      {lockedDrawn.length > 0 && (
        <div className="flex flex-wrap items-center gap-x-5 gap-y-2 text-xs">
          <div className="flex min-h-9 items-center gap-2">
            <Checkbox
              id={`${uid}-isolations`}
              checked={showIsolations}
              onCheckedChange={(c) => setShowIsolations(c === true)}
            />
            <Label htmlFor={`${uid}-isolations`} className="font-normal">
              {copy.map.showIsolations} ({lockedDrawn.length})
            </Label>
          </div>
          <span className="inline-flex items-center gap-2">
            <span className="swatch swatch--lockout" aria-hidden="true" />
            {copy.map.legendLockout}
          </span>
        </div>
      )}
      {unsafeDrawn.length > 0 && (
        <div className="flex flex-wrap items-center gap-x-5 gap-y-2 text-xs">
          <div className="flex min-h-9 items-center gap-2">
            <Checkbox id={`${uid}-unsafe`} checked={showUnsafe} onCheckedChange={(c) => setShowUnsafe(c === true)} />
            <Label htmlFor={`${uid}-unsafe`} className="font-normal">
              {copy.map.showUnsafeAir} ({unsafeDrawn.length})
            </Label>
          </div>
          <span className="inline-flex items-center gap-2">
            <span className="swatch swatch--unsafe" aria-hidden="true" />
            {copy.map.legendUnsafeAir}
          </span>
        </div>
      )}
      {sheets.length > 0 && (
        <div className="plan__scale">
          <span className="plan__bar" style={{ width: barM * scale }} />
          <span>{copy.plan.scaleBar(barM)}</span>
        </div>
      )}
    </div>
  );
}
