// The spaces with their verdicts, grouped by level: the accessible
// alternative to the 3D view and the phone fallback. One tab stop for the
// whole list; arrow keys, Home and End move between spaces.

import { useRef, type KeyboardEvent } from "react";

import type { SpaceView, Verdict as VerdictValue } from "../api/queries";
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
}: {
  groups: readonly SpaceGroup[];
  verdicts: ReadonlyMap<string, VerdictValue>;
  /** False: every verdict is grey "not current". */
  current: boolean;
  selected: string | null;
  onSelect(space: string): void;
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
    <div className="space-list" ref={listRef}>
      <h2 id="space-list-title" className="space-list__title">
        {copy.map.spaces}
      </h2>
      <p id="space-list-hint" className="visually-hidden">
        {copy.map.spacesHint}
      </p>
      <ul className="space-list__groups" aria-labelledby="space-list-title" aria-describedby="space-list-hint">
        {groups.map((g) => (
          <li key={g.level ?? "other"}>
            <div role="group" aria-labelledby={`level-${g.level ?? "other"}`}>
              <h3 id={`level-${g.level ?? "other"}`} className="space-list__level">
                {g.title}
              </h3>
              <ul className="space-list__items">
                {g.spaces.map((s) => (
                  <li key={s.id}>
                    <button
                      type="button"
                      className="space-row"
                      data-space={s.id}
                      aria-pressed={selected === s.id}
                      tabIndex={s.id === tabStop ? 0 : -1}
                      onClick={() => onSelect(s.id)}
                      onKeyDown={(e) => onKeyDown(e, s.id)}
                    >
                      <span className="space-row__name">
                        {s.name}
                        {s.level && <span className="muted small"> ({copy.map.wholeLevel})</span>}
                      </span>
                      <Verdict value={verdicts.get(s.id)} current={current} />
                    </button>
                  </li>
                ))}
              </ul>
            </div>
          </li>
        ))}
      </ul>
    </div>
  );
}
