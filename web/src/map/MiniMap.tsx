// The Overview's mini-map: the site's levels drawn isometric and pulled
// apart, rooms in the server's verdict fills for one work type right now,
// open permits in blue. It asks about the work type last asked on the map
// (this browser session), else the catalog's first. The same greying rules
// as the map: a room without a decision, or any room while the data is not
// current, is grey and dotted, never green. Plain SVG (no three.js); the
// whole card opens the map.

import { useId, useMemo } from "react";
import { Link } from "react-router";

import { cn } from "@/lib/utils";

import { keys } from "../api/keys";
import { NOW, useCatalog, useModel, usePermits, useVerdictMap, type Verdict } from "../api/queries";
import { paths } from "../app/paths";
import { copy } from "../copy";
import { useShownCurrent } from "../live/LiveProvider";
import { ENDED_STATES } from "../permits/lifecycle";
import { shownVerdict, type VerdictShown } from "../verdict/Verdict";
import { isoLevels, SLAB_THICKNESS } from "./iso";
import { bounds3, projectShape, roomSpaces, zOnSheet } from "./plan";
import { readQuestion } from "./question";

/**
 * The site's verdicts for one work type right now, as the map would show
 * them: `current` only while the feed is current and the last fetch
 * succeeded (a failed refetch keeps old data, which is never shown).
 */
export function useMapNow(site: string) {
  const model = useModel(site);
  const catalog = useCatalog(site);
  const wanted = useMemo(() => readQuestion(site)?.work ?? null, [site]);
  const workTypes = catalog.data?.work_types;
  const workType = workTypes?.find((w) => w.id === wanted) ?? workTypes?.[0];
  const verdictMap = useVerdictMap(site, workType?.id, NOW);
  const fresh = useShownCurrent(keys.verdictMap(site, { workType: workType?.id ?? "", start: NOW }));
  const data = verdictMap.status === "success" ? verdictMap.data : undefined;
  const verdicts = useMemo(
    () => new Map<string, Verdict>((data ?? []).map((v) => [v.space, v.decision.verdict])),
    [data],
  );
  const spaces = useMemo(() => model.data?.spaces ?? [], [model.data]);
  // Rooms as the plans draw them: on a level, not levels, not containers.
  const roomIds = useMemo(() => roomSpaces(spaces).map((s) => s.id), [spaces]);
  return { spaces, workType, verdicts, roomIds, current: fresh && data !== undefined };
}

const ROOM_CLASSES: Record<VerdictShown, string> = {
  green: "fill-verdict-ok-bg stroke-verdict-ok",
  conditional: "fill-verdict-ctl-bg stroke-verdict-ctl",
  red: "fill-verdict-no-bg stroke-verdict-no",
  // Not current: grey and dotted, never green.
  unknown: "fill-verdict-unk-bg stroke-verdict-unk [stroke-dasharray:2_1.5]",
};

export function MiniMap({ site, className }: { site: string; className?: string }) {
  const { spaces, workType, verdicts, current } = useMapNow(site);
  const permits = usePermits(site);
  const drawing = useMemo(() => isoLevels(spaces), [spaces]);
  const captionId = useId();
  const open = useMemo(
    () =>
      (permits.data ?? [])
        .filter((p) => !ENDED_STATES.has(p.state))
        .map((p) => ({ id: p.id, parts: projectShape(p.volume), b: bounds3(p.volume) })),
    [permits.data],
  );

  return (
    // The caption sits beside the link, not in it: a link's name is its label,
    // and visible text inside it would have to be part of that name.
    <div
      className={cn(
        "relative rounded-2xl bg-white/70 p-3 text-foreground backdrop-blur-sm transition-shadow hover:shadow-md",
        className,
      )}
    >
      {/* The link's description: "Not current" reaches a screen reader too. */}
      <span id={captionId} className="flex items-center justify-between gap-2 px-1 pb-1.5 text-xs font-bold text-muted-foreground">
        <span className="truncate">{workType === undefined ? copy.map.title : copy.overview.miniMapCaption(workType.name)}</span>
        {/* A space between the two parts of the description (none shown in the flex row). */}{" "}
        <span className={cn("shrink-0", current && "text-primary")}>
          {current ? copy.overview.miniMapLive : copy.verdict.unknown}
        </span>
      </span>
      <Link
        to={paths.map(site)}
        aria-label={copy.overview.miniMap}
        aria-describedby={captionId}
        className="block no-underline outline-none after:absolute after:inset-0 after:rounded-2xl focus-visible:after:ring-[3px] focus-visible:after:ring-ring"
      >
        <svg viewBox={drawing.viewBox} className="mx-auto block h-auto max-h-[26rem] w-full" aria-hidden="true" focusable="false">
          {/* The lowest level first: the ones above are drawn over it. */}
          {[...drawing.levels].reverse().map((l) => (
            <g key={l.level.id}>
              <polygon points={l.slab} transform={`translate(0 ${SLAB_THICKNESS})`} className="fill-hairline" />
              <polygon points={l.slab} className="fill-white stroke-edge" strokeWidth={0.7} />
              {l.rooms.map((r, i) => {
                const v = shownVerdict(verdicts.get(r.space.id), current);
                return (
                  <polygon
                    key={`${r.space.id}-${i}`}
                    points={r.points}
                    data-space={r.space.id}
                    data-verdict={v}
                    className={ROOM_CLASSES[v]}
                    strokeWidth={1}
                  />
                );
              })}
              {open
                .filter((p) => zOnSheet(l.zMin, l.zMax, p.b.min[2], p.b.max[2]))
                .flatMap((p) =>
                  drawing.toPoints(p.parts, l).map((pts, i) => (
                    <polygon
                      key={`${p.id}-${i}`}
                      points={pts}
                      data-permit={p.id}
                      className="fill-primary stroke-primary"
                      fillOpacity={0.15}
                      strokeWidth={1.2}
                    />
                  )),
                )}
            </g>
          ))}
        </svg>
      </Link>
    </div>
  );
}
