// "Find a permit or room": filters the permits and spaces already loaded
// (permit id and title, space name) and opens the one picked: a permit's
// page, or the map with that room selected (`?space=`). Display only; it
// asks the server nothing new.

import { FileTextIcon, MapPinIcon, SearchIcon } from "lucide-react";
import { useId, useMemo, useState, type KeyboardEvent } from "react";
import { useLocation, useNavigate } from "react-router";

import { Input } from "@/components/ui/input";
import { cn } from "@/lib/utils";

import { useModel, usePermits } from "../api/queries";
import { copy, stateName } from "../copy";
import { levelOf } from "../map/SpaceList";
import { usePermitTitle } from "../permits/usePermitTitle";
import { mapSpacePath, paths, type SpacePickState } from "./paths";

/** How many permits, and how many rooms, are listed at most. */
const MAX_EACH = 6;

let pickSeq = 0;

interface Result {
  kind: "permit" | "room";
  id: string;
  label: string;
  detail: string;
}

export function SiteSearch({
  site,
  autoFocus = false,
  onDone,
  className,
}: {
  site: string;
  autoFocus?: boolean;
  /** Called after a result is opened (or Escape on an empty box). */
  onDone?: () => void;
  className?: string;
}) {
  const navigate = useNavigate();
  const location = useLocation();
  const permits = usePermits(site);
  const model = useModel(site);
  const title = usePermitTitle(site);
  const id = useId();
  const [query, setQuery] = useState("");
  const [open, setOpen] = useState(false);
  const [active, setActive] = useState(0);

  const q = query.trim().toLowerCase();
  const results = useMemo<Result[]>(() => {
    if (q === "") return [];
    const found: Result[] = [];
    let n = 0;
    for (const p of permits.data ?? []) {
      if (n >= MAX_EACH) break;
      const t = title(p);
      if (!p.id.toLowerCase().includes(q) && !t.toLowerCase().includes(q)) continue;
      found.push({ kind: "permit", id: p.id, label: t, detail: stateName(p.state) });
      n++;
    }
    const spaces = model.data?.spaces ?? [];
    const byId = new Map(spaces.map((s) => [s.id, s]));
    n = 0;
    for (const s of spaces) {
      if (n >= MAX_EACH) break;
      if (!s.name.toLowerCase().includes(q)) continue;
      const level = levelOf(s, byId);
      const levelName = level === null || level === s.id ? "" : (byId.get(level)?.name ?? "");
      found.push({ kind: "room", id: s.id, label: s.name, detail: levelName });
      n++;
    }
    return found;
  }, [q, permits.data, model.data, title]);

  const shown = open && q !== "";
  // Nothing found yet while a source is still loading is not "no match".
  const loading = permits.isPending || model.isPending;
  const current = Math.min(active, Math.max(results.length - 1, 0));
  const optionId = (i: number) => `${id}-option-${i}`;

  const pick = (r: Result) => {
    setQuery("");
    setOpen(false);
    if (r.kind === "permit") {
      navigate(paths.permit(site, r.id));
    } else {
      // Already on the map: the question asked stays.
      const onMap = location.pathname === paths.map(site);
      const keep = onMap ? new URLSearchParams(location.search) : undefined;
      const state: SpacePickState = { spacePick: ++pickSeq };
      navigate(mapSpacePath(site, r.id, keep), { state });
    }
    onDone?.();
  };

  const onKeyDown = (e: KeyboardEvent<HTMLInputElement>) => {
    if (e.key === "ArrowDown" || e.key === "ArrowUp") {
      if (results.length === 0) return;
      e.preventDefault();
      setOpen(true);
      setActive(e.key === "ArrowDown" ? Math.min(current + 1, results.length - 1) : Math.max(current - 1, 0));
    } else if (e.key === "Enter") {
      const r = results[current];
      if (shown && r !== undefined) {
        e.preventDefault();
        pick(r);
      }
    } else if (e.key === "Escape") {
      if (query !== "") {
        e.preventDefault();
        setQuery("");
        setOpen(false);
      } else {
        onDone?.();
      }
    }
  };

  const group = (kind: Result["kind"], heading: string) => {
    const items = results.map((r, i) => ({ r, i })).filter(({ r }) => r.kind === kind);
    if (items.length === 0) return null;
    const Icon = kind === "permit" ? FileTextIcon : MapPinIcon;
    return (
      <div role="group" aria-labelledby={`${id}-${kind}`} className="py-1">
        <div
          id={`${id}-${kind}`}
          role="presentation"
          className="px-3 pt-1.5 pb-1 text-[0.6875rem] font-semibold tracking-[0.08em] text-muted-foreground uppercase"
        >
          {heading}
        </div>
        {items.map(({ r, i }) => (
          <div
            key={`${r.kind}-${r.id}`}
            id={optionId(i)}
            role="option"
            aria-selected={i === current}
            className="mx-1 flex cursor-pointer items-center gap-3 rounded-xl px-2 py-2 text-sm aria-selected:bg-accent aria-selected:text-accent-foreground"
            // Keep the focus in the box, so the click lands.
            onMouseDown={(e) => e.preventDefault()}
            onMouseEnter={() => setActive(i)}
            onClick={() => pick(r)}
          >
            <Icon aria-hidden="true" className="size-4 shrink-0 text-muted-foreground" />
            {r.kind === "permit" && <span className="font-mono text-xs font-semibold">{r.id}</span>}
            <span className="min-w-0 flex-1 truncate">{r.label}</span>
            {r.detail !== "" && <span className="shrink-0 text-xs text-muted-foreground">{r.detail}</span>}
          </div>
        ))}
      </div>
    );
  };

  return (
    <div className={cn("relative", className)}>
      <SearchIcon
        aria-hidden="true"
        className="pointer-events-none absolute top-1/2 left-3 size-4 -translate-y-1/2 text-muted-foreground"
      />
      <Input
        type="search"
        role="combobox"
        aria-label={copy.shell.search}
        aria-autocomplete="list"
        aria-expanded={shown && results.length > 0}
        // Only while the listbox exists (an id must name an element).
        aria-controls={shown && results.length > 0 ? `${id}-list` : undefined}
        aria-activedescendant={shown && results.length > 0 ? optionId(current) : undefined}
        placeholder={copy.shell.search}
        autoComplete="off"
        autoFocus={autoFocus}
        value={query}
        onChange={(e) => {
          setQuery(e.target.value);
          setActive(0);
          setOpen(true);
        }}
        onFocus={() => setOpen(true)}
        onBlur={() => setOpen(false)}
        onKeyDown={onKeyDown}
        className="h-10 rounded-xl border-transparent bg-secondary pl-9 shadow-none"
      />
      {shown && (
        <div className="absolute top-full right-0 left-0 z-50 mt-1.5 min-w-72 overflow-hidden rounded-xl border bg-popover text-popover-foreground shadow-lg">
          {results.length === 0 ? (
            <p role="status" className="px-3 py-3 text-sm text-muted-foreground">
              {loading ? copy.shell.searchLoading : copy.shell.searchNone}
            </p>
          ) : (
            <div id={`${id}-list`} role="listbox" aria-label={copy.shell.search} className="max-h-96 overflow-y-auto py-1">
              {group("permit", copy.shell.searchPermits)}
              {group("room", copy.shell.searchRooms)}
            </div>
          )}
        </div>
      )}
    </div>
  );
}
