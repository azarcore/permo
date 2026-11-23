// The site map, asked as a question ("Can I do hot work right now?"): the
// server's verdict for every space for a chosen work type and time, as plan
// sheets or a 3D view (loaded lazily, three.js lives only in its chunk)
// beside the answer for the selected room, and an accessible list of spaces.
// When what is shown may not be current, every verdict is grey.

import { Component, lazy, Suspense, useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { Link, useParams, useSearchParams } from "react-router";

import { userMessage } from "../api/client";
import { keys } from "../api/keys";
import {
  NOW,
  useAreas,
  useCatalog,
  useModel,
  usePermits,
  useVerdictMap,
  type PermitView,
  type Verdict as VerdictValue,
} from "../api/queries";
import { isSafetyManager, useSite } from "../api/sites";
import { paths } from "../app/paths";
import { PHONE, useMediaQuery } from "../app/useMediaQuery";
import { ENDED_STATES } from "../permits/lifecycle";
import { copy } from "../copy";
import { useShownCurrent } from "../live/LiveProvider";
import type { PhraseContext } from "../outcome/phrases";
import { AnswerPanel } from "./AnswerPanel";
import { PlanSheets } from "./PlanSheets";
import { QuestionBar } from "./QuestionBar";
import { groupByLevel, levelOf, SpaceList } from "./SpaceList";
import { readStoredView, ViewSwitch, type MapView } from "./ViewSwitch";

const Scene3D = lazy(() => import("./Scene3D"));

const ALL_LEVELS = "";

/** The map's question: what the URL query holds (absent: the default). */
interface Question {
  work: string | null;
  at: string | null;
  until: string | null;
}

const questionKey = (site: string) => `permo.mapQuestion.${site}`;

/** The question last asked on this site in this browser session, if any. */
function readQuestion(site: string): Question | null {
  try {
    const raw = window.sessionStorage.getItem(questionKey(site));
    if (raw === null) return null;
    const v = JSON.parse(raw) as Partial<Question> | null;
    const str = (x: unknown) => (typeof x === "string" && x !== "" ? x : null);
    const q = { work: str(v?.work), at: str(v?.at), until: str(v?.until) };
    return q.work === null && q.at === null && q.until === null ? null : q;
  } catch {
    return null;
  }
}

function writeQuestion(site: string, q: Question) {
  try {
    window.sessionStorage.setItem(questionKey(site), JSON.stringify(q));
  } catch {
    // Not remembered; the question still applies to this visit.
  }
}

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
        <p className="scene__fallback notice" role="status">
          {copy.map.view3dUnavailable}
        </p>
      );
    }
    return this.props.children;
  }
}

function Failed({ error, retry }: { error: unknown; retry: () => void }) {
  return (
    <div className="notice notice--error" role="alert">
      <span className="notice__icon" aria-hidden="true">
        !
      </span>
      <div>
        <p>{userMessage(error)}</p>
        <button type="button" className="button" onClick={retry}>
          {copy.errors.retry}
        </button>
      </div>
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
  // question): it is also cleared when the write changes nothing, and when the
  // URL changes in any way after the write (that navigation has landed, or a
  // newer one replaced it).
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
  const [selected, setSelected] = useState<string | null>(null);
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
    };
  }, [workTypes, permits.data, areas.data, workType]);
  const levelName =
    selectedLevel === null || selectedLevel === selectedSpace?.id
      ? null
      : (byId.get(selectedLevel)?.name ?? null);

  return (
    <section className="screen map" aria-label={copy.map.title}>
      {!(model.isSuccess && catalog.isSuccess && workType !== undefined) && (
        <h1 id="map-title">{copy.map.title}</h1>
      )}
      {(model.isPending || catalog.isPending) && <p className="muted">{copy.map.loading}</p>}
      {model.isError && <Failed error={model.error} retry={() => void model.refetch()} />}
      {catalog.isError && <Failed error={catalog.error} retry={() => void catalog.refetch()} />}

      {model.isSuccess && catalog.isSuccess && (
        <>
          {workType === undefined ? (
            <p className="notice">{copy.map.noWorkTypes}</p>
          ) : (
            <QuestionBar
              workTypes={workTypes}
              workType={workType}
              onWorkType={(id) => setParam("work", id)}
              time={time}
              onTime={(t) => setParam("at", t === NOW ? null : t)}
              end={end}
              onEnd={(e) => setParam("until", e ?? null)}
            />
          )}
          {verdictMap.isError && (
            <Failed error={verdictMap.error} retry={() => void verdictMap.refetch()} />
          )}

          <div className="map__toolbar">
            <ViewSwitch value={view} onChange={setView} />
            {levels.length > 0 &&
              (phone ? (
                <div className="level-tabs" role="tablist" aria-label={copy.map.level}>
                  {levels.map((l) => (
                    <button
                      key={l.id}
                      type="button"
                      role="tab"
                      className="level-tabs__tab"
                      aria-selected={level === l.id}
                      aria-label={l.name}
                      onClick={() => setLevelPick(l.id)}
                    >
                      {levelTabText(l.name)}
                    </button>
                  ))}
                </div>
              ) : (
                <label className="field map__level">
                  <span>{copy.map.level}</span>
                  <select
                    value={level}
                    onChange={(e) => setLevelPick(e.target.value === ALL_LEVELS ? null : e.target.value)}
                  >
                    <option value={ALL_LEVELS}>{copy.map.allLevels}</option>
                    {levels.map((l) => (
                      <option key={l.id} value={l.id}>
                        {l.name}
                      </option>
                    ))}
                  </select>
                </label>
              ))}
            {isSafetyManager(siteQuery.data?.roles_of_caller) && (
              <Link className="map__areas" to={paths.areas(site)}>
                {copy.map.areasLink}
              </Link>
            )}
          </div>

          <div className="map__body">
            <div className="map__view">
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
                />
              ) : (
                <SceneBoundary>
                  <Suspense fallback={<p className="muted scene__loading">{copy.map.view3dLoading}</p>}>
                    <Scene3D
                      spaces={spaces}
                      level={level === ALL_LEVELS ? null : level}
                      verdicts={verdicts}
                      current={current}
                      selected={selected}
                      onSelect={setSelected}
                      permits={shownPermits}
                      areas={areas.data ?? []}
                    />
                  </Suspense>
                </SceneBoundary>
              )}
            </div>
            <aside className="map__side">
              {selectedSpace === undefined ? (
                <p className="muted">{copy.map.selectHint}</p>
              ) : (
                <AnswerPanel
                  decision={decisions.get(selectedSpace.id)}
                  space={selectedSpace}
                  levelName={levelName}
                  current={current}
                  picked={time !== NOW}
                  phrases={phrases}
                />
              )}
            </aside>
          </div>
          <SpaceList
            groups={groups}
            verdicts={verdicts}
            current={current}
            selected={selected}
            onSelect={setSelected}
          />
        </>
      )}
    </section>
  );
}
