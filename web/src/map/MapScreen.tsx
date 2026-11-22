// The site map: the server's verdict for every space for a chosen work type
// and time, as a 3D view (loaded lazily, three.js lives only in its chunk)
// beside an accessible list of spaces, and the decision of the selected
// space. When what is shown may not be current, every verdict is grey.

import { Component, lazy, Suspense, useMemo, useState, type ReactNode } from "react";
import { useParams, useSearchParams } from "react-router";

import { userMessage } from "../api/client";
import { keys } from "../api/keys";
import { AreaControls } from "../areas/AreaControls";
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
import { copy } from "../copy";
import { useShownCurrent } from "../live/LiveProvider";
import { DecisionPanel } from "./DecisionPanel";
import { groupByLevel, levelOf, SpaceList } from "./SpaceList";
import { WorkTimeBar } from "./WorkTimeBar";

const Scene3D = lazy(() => import("./Scene3D"));

/**
 * Permit states whose volume no longer counts (not drawn). Expired and
 * awaiting-close permits still block until closed, so they are drawn.
 */
const ENDED_STATES: ReadonlySet<string> = new Set(["closed", "rejected", "cancelled"]);

const ALL_LEVELS = "";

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

  const workTypes = catalog.data?.work_types ?? [];
  const wanted = params.get("work");
  const workType = workTypes.find((w) => w.id === wanted)?.id ?? workTypes[0]?.id;
  const time = params.get("at") ?? NOW;
  const end = params.get("until") ?? undefined;
  const verdictMap = useVerdictMap(site, workType, time, end);
  const verdictCurrent = useShownCurrent(
    keys.verdictMap(site, { workType: workType ?? "", start: time, end }),
  );

  const [level, setLevel] = useState(ALL_LEVELS);
  const [selected, setSelected] = useState<string | null>(null);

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
  const visible = useMemo(
    () =>
      new Set(
        spaces
          .filter((s) => level === ALL_LEVELS || levelOf(s, byId) === level)
          .map((s) => s.id),
      ),
    [spaces, byId, level],
  );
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
  const selectedSpace = selected === null ? undefined : byId.get(selected);

  return (
    <section className="screen map" aria-labelledby="map-title">
      <header className="map__header">
        <h1 id="map-title">{copy.map.title}</h1>
        <p className="muted">{copy.map.intro}</p>
      </header>

      {(model.isPending || catalog.isPending) && <p className="muted">{copy.map.loading}</p>}
      {model.isError && <Failed error={model.error} retry={() => void model.refetch()} />}
      {catalog.isError && <Failed error={catalog.error} retry={() => void catalog.refetch()} />}

      {model.isSuccess && catalog.isSuccess && (
        <>
          {workType === undefined ? (
            <p className="notice">{copy.map.noWorkTypes}</p>
          ) : (
            <WorkTimeBar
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

          {levels.length > 0 && (
            <label className="field map__level">
              <span>{copy.map.level}</span>
              <select value={level} onChange={(e) => setLevel(e.target.value)}>
                <option value={ALL_LEVELS}>{copy.map.allLevels}</option>
                {levels.map((l) => (
                  <option key={l.id} value={l.id}>
                    {l.name}
                  </option>
                ))}
              </select>
            </label>
          )}

          <div className="map__body">
            <div className="map__scene">
              <SceneBoundary>
                <Suspense fallback={<p className="muted scene__loading">{copy.map.view3dLoading}</p>}>
                  <Scene3D
                    spaces={spaces}
                    visible={visible}
                    verdicts={verdicts}
                    current={current}
                    selected={selected}
                    onSelect={setSelected}
                    permits={shownPermits}
                    areas={areas.data ?? []}
                  />
                </Suspense>
              </SceneBoundary>
            </div>
            <div className="map__side">
              <div className="map__decision">
                {selectedSpace === undefined ? (
                  <p className="muted">{copy.map.selectHint}</p>
                ) : (
                  <DecisionPanel
                    decision={decisions.get(selectedSpace.id)}
                    space={selectedSpace}
                    current={current}
                  />
                )}
              </div>
              <SpaceList
                groups={groups}
                verdicts={verdicts}
                current={current}
                selected={selected}
                onSelect={setSelected}
              />
            </div>
          </div>
        </>
      )}
      <AreaControls site={site} />
    </section>
  );
}
