// The site map, asked as a question ("Can I do hot work right now?"): the
// server's verdict for every space for a chosen work type and time. Three
// columns: the list of spaces, the plan sheets or 3D view (loaded lazily,
// three.js lives only in its chunk), and the answer for the selected room.
// The page header is the question, with Plans|3D and the level as actions.
// A phone gets one column. `?space=<id>` selects a room (the site search
// opens rooms that way). When what is shown may not be current, every
// verdict is grey.

import { FenceIcon, LayersIcon, MousePointerClickIcon, RotateCcwIcon } from "lucide-react";
import { Component, lazy, Suspense, useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { Link, useLocation, useParams, useSearchParams } from "react-router";

import { Button } from "@/components/ui/button";
import { Card } from "@/components/ui/card";
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from "@/components/ui/select";
import { Tabs, TabsList, TabsTrigger } from "@/components/ui/tabs";
import { cn } from "@/lib/utils";

import { userMessage } from "../api/client";
import { keys } from "../api/keys";
import {
  NOW,
  useAreas,
  useCatalog,
  useGas,
  useIsolations,
  useModel,
  usePermits,
  useVerdictMap,
  type PermitView,
  type Verdict as VerdictValue,
} from "../api/queries";
import { isSafetyManager, useSite } from "../api/sites";
import { PageHeader } from "../app/PageHeader";
import { paths, type SpacePickState } from "../app/paths";
import { SOFT_CARD } from "../app/soft";
import { PHONE, useMediaQuery } from "../app/useMediaQuery";
import { ENDED_STATES } from "../permits/lifecycle";
import { copy } from "../copy";
import { useShownCurrent } from "../live/LiveProvider";
import { unsafeSpaces } from "../gas/model";
import { lockedOutSpaces, systemNames } from "../isolations/model";
import type { PhraseContext } from "../outcome/phrases";
import { AnswerPanel } from "./AnswerPanel";
import { PlanSheets } from "./PlanSheets";
import { readQuestion, writeQuestion, type Question } from "./question";
import { QuestionBar } from "./QuestionBar";
import { groupByLevel, levelOf, SpaceList } from "./SpaceList";
import { readStoredView, ViewSwitch, type MapView } from "./ViewSwitch";

const Scene3D = lazy(() => import("./Scene3D"));

const ALL_LEVELS = "";
/** The level picker's "All levels" (a Select item needs a non-empty value). */
const ALL_LEVELS_ITEM = "*all*";

/**
 * How long a restored question may wait for its URL write to land. Normally
 * it lands on the next render; if a navigation superseded it unseen (back to
 * the same address), the restore is dropped after this, so it never keeps
 * suppressing the remembering of the question for good.
 */
const RESTORE_FALLBACK_MS = 2_000;

/** "Level 3" -> "L3"; any other level name stays whole. */
function levelTabText(name: string): string {
  const m = /^level\s+(\S+)$/i.exec(name.trim());
  return m?.[1] === undefined ? name : `L${m[1]}`;
}

/** The 3D view failed (no WebGL, chunk failed to load): the list remains. */
class SceneBoundary extends Component<{ children: ReactNode }, { failed: boolean }> {
  state = { failed: false };

  static getDerivedStateFromError() {
    return { failed: true };
  }

  render() {
    if (this.state.failed) {
      return (
        <p className="grid min-h-32 place-items-center p-6 text-center text-sm text-muted-foreground" role="status">
          {copy.map.view3dUnavailable}
        </p>
      );
    }
    return this.props.children;
  }
}

function Failed({ error, retry, what }: { error: unknown; retry: () => void; what?: string }) {
  return (
    <div role="alert" className="flex flex-wrap items-center gap-3 rounded-2xl border border-dashed bg-card p-4 text-sm">
      <p className="min-w-0 flex-1">
        {what !== undefined && `${what} `}
        {userMessage(error)}
      </p>
      <Button variant="outline" size="sm" onClick={retry}>
        <RotateCcwIcon aria-hidden="true" />
        {copy.errors.retry}
      </Button>
    </div>
  );
}

export function MapScreen() {
  const { site = "" } = useParams();
  const [params, setParams] = useSearchParams();
  const model = useModel(site);
  const catalog = useCatalog(site);
  const areas = useAreas(site);
  const permits = usePermits(site);
  const isolations = useIsolations(site);
  const gas = useGas(site);
  const siteQuery = useSite(site);
  const phone = useMediaQuery(PHONE);

  // Opened with no question in the URL: the last one asked on this site this
  // session comes back (a "right now" question has no `at`, so it stays "right
  // now"). It is put in the URL at once; until then it is read from here.
  const [restored, setRestored] = useState<Question | null>(() =>
    params.has("work") || params.has("at") || params.has("until") ? null : readQuestion(site),
  );
  const urlWork = params.get("work");
  const urlAt = params.get("at");
  const urlUntil = params.get("until");
  // The router applies a navigation as a transition, so `restored` is cleared
  // only once the URL carries the question: clearing it in the same effect
  // could render a frame with neither (the default question, wrongly asked).
  // It must never stay set for good, though (it suppresses remembering the
  // question): it is also cleared when the write changes nothing, when the
  // URL changes in any way after the write (that navigation has landed, or a
  // newer one replaced it), and, failing all that, after RESTORE_FALLBACK_MS.
  const search = params.toString();
  const searchAtWrite = useRef<string | null>(null);
  useEffect(() => {
    if (restored === null || searchAtWrite.current !== null) return;
    let noop = false;
    setParams(
      (prev) => {
        const next = new URLSearchParams(prev);
        if (restored.work !== null) next.set("work", restored.work);
        if (restored.at !== null) next.set("at", restored.at);
        if (restored.until !== null) next.set("until", restored.until);
        noop = next.toString() === prev.toString();
        return next;
      },
      { replace: true },
    );
    searchAtWrite.current = search;
    if (noop) setRestored(null);
  }, [restored, setParams, search]);
  const questionInUrl = urlWork !== null || urlAt !== null || urlUntil !== null;
  useEffect(() => {
    if (restored === null || searchAtWrite.current === null) return;
    if (questionInUrl || search !== searchAtWrite.current) setRestored(null);
  }, [restored, questionInUrl, search]);
  // Last resort: a write superseded unseen (a navigation back to the same
  // address) changes nothing the effects above can see.
  useEffect(() => {
    if (restored === null) return;
    const timer = setTimeout(() => setRestored(null), RESTORE_FALLBACK_MS);
    return () => clearTimeout(timer);
  }, [restored]);
  useEffect(() => {
    if (restored === null) writeQuestion(site, { work: urlWork, at: urlAt, until: urlUntil });
  }, [site, restored, urlWork, urlAt, urlUntil]);

  const workTypes = useMemo(() => catalog.data?.work_types ?? [], [catalog.data]);
  const wanted = urlWork ?? restored?.work ?? null;
  const workType = workTypes.find((w) => w.id === wanted)?.id ?? workTypes[0]?.id;
  const time = urlAt ?? restored?.at ?? NOW;
  const end = urlUntil ?? restored?.until ?? undefined;
  const verdictMap = useVerdictMap(site, workType, time, end);
  const verdictCurrent = useShownCurrent(
    keys.verdictMap(site, { workType: workType ?? "", start: time, end }),
  );

  // The level the user picked (null: none yet); kept across view switches.
  const [levelPick, setLevelPick] = useState<string | null>(null);
  // `?space=` selects a room when the map opens, and again on each new pick
  // from the site search (a fresh `spacePick` in the navigation state), even
  // of the same room. Changing the question keeps the selection.
  const location = useLocation();
  const urlSpace = params.get("space");
  const pick = (location.state as Partial<SpacePickState> | null)?.spacePick;
  const [selected, setSelected] = useState<string | null>(urlSpace);
  const lastPick = useRef(pick);
  useEffect(() => {
    if (pick === undefined || pick === lastPick.current) return;
    lastPick.current = pick;
    if (urlSpace === null) return;
    setSelected(urlSpace);
    // Its level is shown (a phone shows the selected room's level).
    setLevelPick(null);
  }, [pick, urlSpace]);
  const [view, setView] = useState<MapView>(readStoredView);

  const setParam = (name: string, value: string | null) =>
    setParams(
      (prev) => {
        const next = new URLSearchParams(prev);
        if (value === null) next.delete(name);
        else next.set(name, value);
        return next;
      },
      { replace: true },
    );

  const spaces = useMemo(() => model.data?.spaces ?? [], [model.data]);
  const byId = useMemo(() => new Map(spaces.map((s) => [s.id, s])), [spaces]);
  const levels = useMemo(() => spaces.filter((s) => s.level), [spaces]);
  // A phone shows one level: the picked one, else the one holding the
  // selected room, else the first. Elsewhere none picked means all levels.
  const selectedSpace = selected === null ? undefined : byId.get(selected);
  const selectedLevel = selectedSpace === undefined ? null : levelOf(selectedSpace, byId);
  const level: string = useMemo(() => {
    if (levelPick !== null && levels.some((l) => l.id === levelPick)) return levelPick;
    if (!phone) return ALL_LEVELS;
    return (
      levels.find((l) => l.id === selectedLevel)?.id ?? levels[0]?.id ?? ALL_LEVELS
    );
  }, [levelPick, levels, phone, selectedLevel]);
  const groups = useMemo(
    () =>
      groupByLevel(spaces).filter((g) => level === ALL_LEVELS || g.level === level),
    [spaces, level],
  );

  // A failed refetch keeps old data: only a successful last fetch is shown.
  const verdictData = verdictMap.status === "success" ? verdictMap.data : undefined;
  const decisions = useMemo(
    () => new Map((verdictData ?? []).map((v) => [v.space, v.decision])),
    [verdictData],
  );
  const verdicts = useMemo(() => {
    const out = new Map<string, VerdictValue>();
    for (const [space, d] of decisions) out.set(space, d.verdict);
    return out;
  }, [decisions]);
  // Grey while retrying or re-fetching after an invalidation, too.
  const current = verdictCurrent && verdictData !== undefined;

  const shownPermits = useMemo<PermitView[]>(
    () => (permits.data ?? []).filter((p) => !ENDED_STATES.has(p.state)),
    [permits.data],
  );

  const phrases = useMemo<PhraseContext>(() => {
    const workTypeNames = new Map(workTypes.map((w) => [w.id, w.name]));
    return {
      permits: new Map((permits.data ?? []).map((p) => [p.id, p])),
      workTypes: workTypeNames,
      areas: new Map((areas.data ?? []).map((a) => [a.area, a])),
      requestedWorkType: workType === undefined ? undefined : workTypeNames.get(workType),
      systems: systemNames(isolations.data),
    };
  }, [workTypes, permits.data, areas.data, workType, isolations.data]);
  // Spaces served by a held system: the views mark them "locked out".
  const lockedOut = useMemo(() => lockedOutSpaces(isolations.data, spaces), [isolations.data, spaces]);
  // Leaf spaces whose air is unsafe: the views mark them "unsafe air".
  const unsafeAir = useMemo(() => unsafeSpaces(gas.data), [gas.data]);
  const levelName =
    selectedLevel === null || selectedLevel === selectedSpace?.id
      ? null
      : (byId.get(selectedLevel)?.name ?? null);

  const ready = model.isSuccess && catalog.isSuccess;
  const manager = isSafetyManager(siteQuery.data?.roles_of_caller);

  const levelFilter =
    levels.length === 0 ? null : phone ? (
      <Tabs value={level} onValueChange={setLevelPick}>
        <TabsList aria-label={copy.map.level}>
          {levels.map((l) => (
            <TabsTrigger
              key={l.id}
              value={l.id}
              aria-label={l.name}
              // No tab panel: the plan below is the one view of every tab.
              aria-controls={undefined}
              className="min-w-11 tabular-nums"
              onClick={() => setLevelPick(l.id)}
            >
              {levelTabText(l.name)}
            </TabsTrigger>
          ))}
        </TabsList>
      </Tabs>
    ) : (
      <Select
        value={level === ALL_LEVELS ? ALL_LEVELS_ITEM : level}
        onValueChange={(v) => setLevelPick(v === ALL_LEVELS_ITEM ? null : v)}
      >
        <SelectTrigger aria-label={copy.map.level} className="w-44 rounded-xl bg-background">
          <LayersIcon aria-hidden="true" />
          <SelectValue />
        </SelectTrigger>
        <SelectContent align="end">
          <SelectItem value={ALL_LEVELS_ITEM}>{copy.map.allLevels}</SelectItem>
          {levels.map((l) => (
            <SelectItem key={l.id} value={l.id}>
              {l.name}
            </SelectItem>
          ))}
        </SelectContent>
      </Select>
    );

  const viewCard = (
    <Card className={cn(SOFT_CARD, "min-w-0 gap-0 p-3 md:p-4")}>
      {view === "plans" ? (
        <PlanSheets
          spaces={spaces}
          level={level === ALL_LEVELS ? null : level}
          verdicts={verdicts}
          current={current}
          selected={selected}
          onSelect={setSelected}
          permits={shownPermits}
          areas={areas.data ?? []}
          lockedOut={lockedOut}
          unsafeAir={unsafeAir}
        />
      ) : (
        <SceneBoundary>
          <Suspense
            fallback={
              <p className="grid min-h-32 place-items-center text-sm text-muted-foreground">{copy.map.view3dLoading}</p>
            }
          >
            <Scene3D
              spaces={spaces}
              level={level === ALL_LEVELS ? null : level}
              verdicts={verdicts}
              current={current}
              selected={selected}
              onSelect={setSelected}
              permits={shownPermits}
              areas={areas.data ?? []}
              lockedOut={lockedOut}
              unsafeAir={unsafeAir}
            />
          </Suspense>
        </SceneBoundary>
      )}
    </Card>
  );

  const answer =
    selectedSpace === undefined ? (
      <Card className="items-center gap-3 rounded-2xl border-0 bg-tile px-6 py-10 text-center shadow-none">
        <span className="grid size-11 place-items-center rounded-xl bg-icon-tile">
          <MousePointerClickIcon aria-hidden="true" className="size-5 text-muted-foreground" />
        </span>
        <p className="max-w-56 text-sm font-semibold text-muted-foreground">{copy.map.selectHint}</p>
      </Card>
    ) : (
      <AnswerPanel
        decision={decisions.get(selectedSpace.id)}
        space={selectedSpace}
        levelName={levelName}
        current={current}
        picked={time !== NOW}
        phrases={phrases}
      />
    );

  const list = (
    <SpaceList
      groups={groups}
      verdicts={verdicts}
      lockedOut={lockedOut}
      unsafeAir={unsafeAir}
      current={current}
      selected={selected}
      onSelect={setSelected}
      className={cn(!phone && "max-xl:order-last lg:max-xl:col-span-2 xl:sticky xl:top-24 xl:max-h-[calc(100svh-7.5rem)]")}
    />
  );

  return (
    <section className="grid gap-6" aria-label={copy.map.title}>
      {ready && workType !== undefined ? (
        <PageHeader
          help="map"
          titleId="map-title"
          eyebrow={model.data.name}
          title={
            <QuestionBar
              workTypes={workTypes}
              workType={workType}
              onWorkType={(id) => setParam("work", id)}
              time={time}
              onTime={(t) => setParam("at", t === NOW ? null : t)}
              end={end}
              onEnd={(e) => setParam("until", e ?? null)}
            />
          }
          subtitle={copy.map.subtitle}
          actions={
            <>
              <ViewSwitch value={view} onChange={setView} />
              {levelFilter}
              {manager && (
                <Button asChild variant="outline">
                  <Link to={paths.areas(site)}>
                    <FenceIcon aria-hidden="true" />
                    {copy.map.areasLink}
                  </Link>
                </Button>
              )}
            </>
          }
        />
      ) : (
        <PageHeader help="map" titleId="map-title" title={copy.map.title} />
      )}
      {(model.isPending || catalog.isPending) && <p className="text-sm text-muted-foreground">{copy.map.loading}</p>}
      {model.isError && <Failed error={model.error} retry={() => void model.refetch()} />}
      {catalog.isError && <Failed error={catalog.error} retry={() => void catalog.refetch()} />}

      {ready && (
        <>
          {workType === undefined && (
            <p className="rounded-2xl bg-tile p-4 text-sm font-semibold">{copy.map.noWorkTypes}</p>
          )}
          {verdictMap.isError && <Failed error={verdictMap.error} retry={() => void verdictMap.refetch()} />}
          {/* No lockout marking is ever drawn from a failed or pending read: it says so. */}
          {isolations.isError && (
            <Failed what={copy.isolations.loadFailed} error={isolations.error} retry={() => void isolations.refetch()} />
          )}
          {isolations.isPending && <p className="text-sm text-muted-foreground">{copy.check.isolationsLoading}</p>}
          {/* Nor is unsafe air ever left unmarked silently: a failed or pending gas read says so. */}
          {gas.isError && <Failed what={copy.gas.loadFailed} error={gas.error} retry={() => void gas.refetch()} />}
          {gas.isPending && <p className="text-sm text-muted-foreground">{copy.gas.loading}</p>}
          {workType === undefined && (
            <div className="flex flex-wrap items-center gap-2">
              <ViewSwitch value={view} onChange={setView} />
              {levelFilter}
            </div>
          )}

          {phone ? (
            <div className="grid gap-4">
              {viewCard}
              {answer}
              {list}
            </div>
          ) : (
            <div className="grid items-start gap-4 lg:grid-cols-[minmax(0,1fr)_18rem] xl:grid-cols-[13.5rem_minmax(0,1fr)_19rem]">
              {list}
              {viewCard}
              <div className="min-w-0 xl:sticky xl:top-24">{answer}</div>
            </div>
          )}
        </>
      )}
    </section>
  );
}
