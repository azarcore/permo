// The spaces with their verdicts, grouped by level: the accessible
// alternative to the 3D view and the phone fallback. One tab stop for the
// whole list; arrow keys, Home and End move between spaces.

import { LockIcon, WindIcon } from "lucide-react";
import { useRef, type KeyboardEvent } from "react";

import { Button } from "@/components/ui/button";
import { Card } from "@/components/ui/card";
import { cn } from "@/lib/utils";

import type { SpaceView, Verdict as VerdictValue } from "../api/queries";
import { CARD_TITLE, SOFT_CARD } from "../app/soft";
import { copy } from "../copy";
import { Verdict } from "../verdict/Verdict";

/** The id of the level `space` is on (itself if it is a level); null: none. */
export function levelOf(space: SpaceView, byId: ReadonlyMap<string, SpaceView>): string | null {
  const seen = new Set<string>();
  let at: SpaceView | undefined = space;
  while (at !== undefined && !seen.has(at.id)) {
    if (at.level) return at.id;
    seen.add(at.id);
    at = at.parent == null ? undefined : byId.get(at.parent);
  }
  return null;
}

export interface SpaceGroup {
  /** The level's id; null for the spaces on no level ("Other"). */
  level: string | null;
  title: string;
  spaces: SpaceView[];
}

/** Levels in model order (each led by the level itself), then "Other". */
export function groupByLevel(spaces: readonly SpaceView[]): SpaceGroup[] {
  const byId = new Map(spaces.map((s) => [s.id, s]));
  const groups = new Map<string | null, SpaceGroup>();
  for (const s of spaces) {
    if (s.level) groups.set(s.id, { level: s.id, title: s.name, spaces: [] });
  }
  const other: SpaceGroup = { level: null, title: copy.map.other, spaces: [] };
  for (const s of spaces) {
    const level = levelOf(s, byId);
    const group = (level === null ? undefined : groups.get(level)) ?? other;
    if (s.level) group.spaces.unshift(s);
    else group.spaces.push(s);
  }
  const out = [...groups.values()];
  if (other.spaces.length > 0) out.push(other);
  return out.filter((g) => g.spaces.length > 0);
}

export function SpaceList({
  groups,
  verdicts,
  current,
  selected,
  onSelect,
  lockedOut,
  unsafeAir,
  className,
}: {
  groups: readonly SpaceGroup[];
  /** Spaces a held system serves: "Locked out" in words (the views' marking is aria-hidden). */
  lockedOut?: ReadonlySet<string>;
  /** Leaf spaces whose air is unsafe: "Unsafe air" in words (the views' marking is aria-hidden). */
  unsafeAir?: ReadonlySet<string>;
  verdicts: ReadonlyMap<string, VerdictValue>;
  /** False: every verdict is grey "not current". */
  current: boolean;
  selected: string | null;
  onSelect(space: string): void;
  className?: string;
}) {
  const listRef = useRef<HTMLDivElement>(null);
  const order = groups.flatMap((g) => g.spaces.map((s) => s.id));
  const tabStop = selected !== null && order.includes(selected) ? selected : order[0];

  const onKeyDown = (e: KeyboardEvent<HTMLButtonElement>, id: string) => {
    const i = order.indexOf(id);
    let next: number;
    if (e.key === "ArrowDown" || e.key === "ArrowRight") next = Math.min(i + 1, order.length - 1);
    else if (e.key === "ArrowUp" || e.key === "ArrowLeft") next = Math.max(i - 1, 0);
    else if (e.key === "Home") next = 0;
    else if (e.key === "End") next = order.length - 1;
    else return;
    e.preventDefault();
    const target = order[next];
    if (target === undefined) return;
    const buttons = listRef.current?.querySelectorAll<HTMLButtonElement>("button[data-space]") ?? [];
    for (const b of buttons) if (b.dataset.space === target) b.focus();
  };

  return (
    <Card className={cn(SOFT_CARD, "gap-0 overflow-hidden py-0", className)}>
      <div className="border-b border-hairline px-4 py-3.5">
        <h2 id="space-list-title" className={CARD_TITLE}>
          {copy.map.spaces}
        </h2>
        <p id="space-list-hint" className="sr-only">
          {copy.map.spacesHint}
        </p>
      </div>
      <div ref={listRef} className="min-h-0 flex-1 overflow-y-auto px-2 pb-2">
        <ul aria-labelledby="space-list-title" aria-describedby="space-list-hint">
          {groups.map((g) => (
            <li key={g.level ?? "other"}>
              <div role="group" aria-labelledby={`level-${g.level ?? "other"}`}>
                <h3
                  id={`level-${g.level ?? "other"}`}
                  className="px-2 pt-3 pb-1 text-[0.6875rem] font-bold tracking-[0.08em] text-muted-foreground uppercase"
                >
                  {g.title}
                </h3>
                <ul className="grid gap-0.5">
                  {g.spaces.map((s) => (
                    <li key={s.id}>
                      <Button
                        variant="ghost"
                        data-space={s.id}
                        aria-pressed={selected === s.id}
                        tabIndex={s.id === tabStop ? 0 : -1}
                        onClick={() => onSelect(s.id)}
                        onKeyDown={(e) => onKeyDown(e, s.id)}
                        className="h-auto min-h-11 w-full flex-col items-start justify-center gap-1 px-2.5 py-2 text-left font-semibold whitespace-normal hover:bg-tile aria-pressed:bg-accent aria-pressed:font-bold aria-pressed:text-accent-foreground"
                      >
                        <span className="min-w-0">
                          {s.name}
                          {s.level && <span className="text-xs text-muted-foreground"> ({copy.map.wholeLevel})</span>}
                        </span>
                        <Verdict value={verdicts.get(s.id)} current={current} />
                        {lockedOut?.has(s.id) === true && (
                          <span className="inline-flex items-center gap-1 text-xs font-semibold">
                            <LockIcon aria-hidden="true" className="size-3.5" />
                            {copy.map.lockedOut}
                          </span>
                        )}
                        {unsafeAir?.has(s.id) === true && (
                          <span className="inline-flex items-center gap-1 text-xs font-semibold">
                            <WindIcon aria-hidden="true" className="size-3.5" />
                            {copy.map.unsafeAir}
                          </span>
                        )}
                      </Button>
                    </li>
                  ))}
                </ul>
              </div>
            </li>
          ))}
        </ul>
      </div>
    </Card>
  );
}
