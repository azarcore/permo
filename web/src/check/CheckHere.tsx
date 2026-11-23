// "Check here": the phone-first, one-task screen. Pick the space (search or
// the list by level), pick the work type, and the server decides and records
// the check; its decision is shown with reasons and required controls. The
// UI decides nothing: when the live feed is not current the recorded verdict
// is shown grey "not current". Imports nothing of the 3D view, and the
// model and catalog come from the client cache when they are there.

import { useMutation } from "@tanstack/react-query";
import { useEffect, useMemo, useRef, useState, type RefObject } from "react";
import { useParams, useSearchParams } from "react-router";

import { api, apiPath, userMessage } from "../api/client";
import { isEventOf, type Decision, type Recorded } from "../api/events";
import {
  toRfc3339,
  useAreas,
  useCatalog,
  useModel,
  usePermits,
  type SpaceView,
  type WorkTypeView,
} from "../api/queries";
import { ErrorNotice } from "../app/ErrorNotice";
import { copy, localName } from "../copy";
import { useLive, type Live } from "../live/LiveProvider";
import { groupByLevel, levelOf } from "../map/SpaceList";
import type { PhraseContext } from "../outcome/phrases";
import { PhoneVerdict } from "./PhoneVerdict";

interface CheckInput {
  space: SpaceView;
  workType: WorkTypeView;
}

interface CheckResult {
  /** The seq the server recorded the check at. */
  seq: number;
  /** The live layer's log epoch when the check was sent. */
  epoch: number;
  /** The live layer's open count when the check was sent. */
  opens: number;
  decision: Decision;
}

/**
 * True when the site may have changed after the check was recorded: a
 * later event other than a check, or a reset log. Staleness by sequence
 * only; the verdict itself is never re-judged here.
 */
function changedSince(result: CheckResult, live: Live): boolean {
  return (
    result.epoch !== live.logEpoch ||
    (live.lastChangeSeq !== null && live.lastChangeSeq > result.seq)
  );
}

/**
 * True while a connection opened after the check was sent has delivered no
 * frame yet: events it replays (recorded after the check) may still come.
 * A check sent on the current connection needs no wait: anything after it
 * arrives live.
 */
function awaitingReplay(result: CheckResult, live: Live): boolean {
  return result.opens !== live.openCount && !live.heardSinceOpen;
}

/** Why a shown result is grey; null: it may be shown in colour. */
function greyReason(result: CheckResult, live: Live): string | null {
  if (!live.current) return copy.decision.notCurrent;
  if (changedSince(result, live)) return copy.check.changed;
  if (awaitingReplay(result, live)) return copy.check.catchingUp;
  return null;
}

/** A 201 that is not a recorded check (never expected from the server). */
class UnexpectedAnswer extends Error {}

function workName(w: WorkTypeView): string {
  return w.name !== "" ? w.name : localName(w.id);
}

function matches(space: SpaceView, query: string): boolean {
  const q = query.trim().toLowerCase();
  return q === "" || space.name.toLowerCase().includes(q) || space.id.toLowerCase().includes(q);
}

export function CheckHere() {
  const { site = "" } = useParams();
  const [params, setParams] = useSearchParams();
  const live = useLive();
  const liveRef = useRef(live);
  useEffect(() => {
    liveRef.current = live;
  }, [live]);
  const model = useModel(site);
  const catalog = useCatalog(site);
  const permits = usePermits(site);
  const areas = useAreas(site);

  const spaces = useMemo(() => model.data?.spaces ?? [], [model.data]);
  const workTypes = useMemo(() => catalog.data?.work_types ?? [], [catalog.data]);
  const space = spaces.find((s) => s.id === params.get("space"));
  // The work type picked for this space (a pick for another space is void;
  // picking a space clears it, so an earlier answer never shows for a new pick).
  const [picked, setPicked] = useState<{ space: string; work: string } | null>(null);
  const workType =
    space !== undefined && picked?.space === space.id
      ? workTypes.find((w) => w.id === picked.work)
      : undefined;

  const phrases = useMemo<PhraseContext>(() => {
    const names = new Map(workTypes.map((w) => [w.id, workName(w)]));
    return {
      permits: new Map((permits.data ?? []).map((p) => [p.id, p])),
      workTypes: names,
      areas: new Map((areas.data ?? []).map((a) => [a.area, a])),
      requestedWorkType: workType === undefined ? undefined : names.get(workType.id),
    };
  }, [workTypes, permits.data, areas.data, workType]);
  // The nearest level above the space (as on the map), not just its parent.
  const levelId = useMemo(
    () => (space === undefined ? null : levelOf(space, new Map(spaces.map((s) => [s.id, s])))),
    [space, spaces],
  );
  const levelName = levelId === null || levelId === space?.id ? null : (spaces.find((s) => s.id === levelId)?.name ?? null);

  const check = useMutation({
    mutationFn: async ({ space: s, workType: w }: CheckInput): Promise<CheckResult> => {
      const { logEpoch: epoch, openCount: opens } = liveRef.current;
      const recorded = await api.post<Recorded>(apiPath`/api/sites/${site}/checks`, {
        work_type: w.id,
        // The space's shape as /model sent it.
        volume: s.shape,
        // From now; no end: the server reads the window as open-ended.
        window: { start: toRfc3339(Date.now()) },
      });
      if (!isEventOf("check_recorded", recorded.event)) throw new UnexpectedAnswer();
      return { seq: recorded.seq, epoch, opens, decision: recorded.event.decision };
    },
  });

  const step = space === undefined ? "space" : workType === undefined ? "work" : "result";
  const headingRef = useRef<HTMLHeadingElement>(null);
  const firstStep = useRef(true);
  useEffect(() => {
    // Each step is its own screen: focus goes to its heading (not on load).
    if (firstStep.current) {
      firstStep.current = false;
      return;
    }
    headingRef.current?.focus();
  }, [step]);

  // A new mutate supersedes any earlier one (its answer is dropped), so
  // clearing the pick is enough to never show an old answer.
  const pickSpace = (id: string | null) => {
    setPicked(null);
    setParams((prev) => {
      const next = new URLSearchParams(prev);
      if (id === null) next.delete("space");
      else next.set("space", id);
      return next;
    });
  };

  const run = (s: SpaceView, w: WorkTypeView) => {
    setPicked({ space: s.id, work: w.id });
    check.mutate({ space: s, workType: w });
  };

  const otherWork = () => setPicked(null);

  return (
    <section className="screen check-here" aria-labelledby="check-title">
      <header>
        <h1 id="check-title">{copy.check.title}</h1>
        {step === "space" && <p className="muted">{copy.check.intro}</p>}
      </header>

      {(model.isPending || catalog.isPending) && <p className="muted">{copy.check.loading}</p>}
      {model.isError && (
        <ErrorNotice message={userMessage(model.error)} onRetry={() => void model.refetch()} />
      )}
      {catalog.isError && (
        <ErrorNotice message={userMessage(catalog.error)} onRetry={() => void catalog.refetch()} />
      )}

      {model.isSuccess && catalog.isSuccess && (
        <>
          {step === "space" && (
            <SpaceStep spaces={spaces} headingRef={headingRef} onPick={(id) => pickSpace(id)} />
          )}

          {step === "work" && space !== undefined && (
            <div className="check-here__step">
              <p className="check-here__chosen">
                <span className="muted">{copy.check.space}: </span>
                <strong>{space.name}</strong>{" "}
                <button type="button" className="button button--quiet" onClick={() => pickSpace(null)}>
                  {copy.check.changeSpace}
                </button>
              </p>
              <h2 ref={headingRef} tabIndex={-1} className="check-here__heading">
                {copy.check.pickWork}
              </h2>
              {workTypes.length === 0 ? (
                <p className="notice">{copy.check.noWorkTypes}</p>
              ) : (
                <ul className="check-here__options">
                  {workTypes.map((w) => (
                    <li key={w.id}>
                      <button type="button" className="check-here__option" onClick={() => run(space, w)}>
                        {workName(w)}
                      </button>
                    </li>
                  ))}
                </ul>
              )}
            </div>
          )}

          {step === "result" && space !== undefined && workType !== undefined && (
            <div className="check-here__step">
              <h2 ref={headingRef} tabIndex={-1} className="check-here__heading">
                {copy.check.forWork(workName(workType))}
              </h2>
              {check.isPending && (
                <p className="check-here__pending" role="status">
                  {copy.check.checking}
                </p>
              )}
              {check.isError && (
                <ErrorNotice
                  message={
                    check.error instanceof UnexpectedAnswer
                      ? copy.check.unexpected
                      : userMessage(check.error)
                  }
                  onRetry={() => run(space, workType)}
                />
              )}
              {check.isSuccess && (
                <CheckResultPanel
                  result={check.data}
                  space={space}
                  levelName={levelName}
                  workTypeName={workName(workType)}
                  phrases={phrases}
                  live={live}
                />
              )}
              <div className="check-here__actions">
                <button
                  type="button"
                  className="button button--primary"
                  disabled={check.isPending}
                  onClick={() => run(space, workType)}
                >
                  {copy.check.again}
                </button>
                <button type="button" className="button" onClick={otherWork}>
                  {copy.check.otherWork}
                </button>
              </div>
            </div>
          )}
        </>
      )}
    </section>
  );
}

function CheckResultPanel({
  result,
  space,
  levelName,
  workTypeName,
  phrases,
  live,
}: {
  result: CheckResult;
  space: SpaceView;
  levelName: string | null;
  workTypeName: string;
  phrases: PhraseContext;
  live: Live;
}) {
  const grey = greyReason(result, live);
  return (
    <PhoneVerdict
      space={space}
      levelName={levelName}
      workTypeName={workTypeName}
      decision={result.decision}
      current={grey === null}
      greyReason={grey}
      phrases={phrases}
      recordedAt={result.decision.evaluated_at}
    />
  );
}

function SpaceStep({
  spaces,
  headingRef,
  onPick,
}: {
  spaces: readonly SpaceView[];
  headingRef: RefObject<HTMLHeadingElement | null>;
  onPick(id: string): void;
}) {
  const [query, setQuery] = useState("");
  const all = useMemo(() => groupByLevel(spaces), [spaces]);
  const groups = all
    .map((g) => ({ ...g, spaces: g.spaces.filter((s) => matches(s, query)) }))
    .filter((g) => g.spaces.length > 0);

  return (
    <div className="check-here__step">
      <h2 ref={headingRef} tabIndex={-1} className="check-here__heading">
        {copy.check.pickSpace}
      </h2>
      {spaces.length === 0 ? (
        <p className="notice">{copy.check.noSpaces}</p>
      ) : (
        <>
          <label className="field check-here__search">
            <span>{copy.check.search}</span>
            <input
              type="search"
              value={query}
              autoComplete="off"
              onChange={(e) => setQuery(e.target.value)}
            />
          </label>
          {groups.length === 0 ? (
            <p className="muted" role="status">
              {copy.check.noMatch}
            </p>
          ) : (
            <ul className="check-here__groups">
              {groups.map((g) => (
                <li key={g.level ?? "other"}>
                  <div role="group" aria-labelledby={`check-level-${g.level ?? "other"}`}>
                    <h3 id={`check-level-${g.level ?? "other"}`} className="check-here__level">
                      {g.title}
                    </h3>
                    <ul className="check-here__options">
                      {g.spaces.map((s) => (
                        <li key={s.id}>
                          <button type="button" className="check-here__option" onClick={() => onPick(s.id)}>
                            {s.name}
                            {s.level && <span className="muted small"> ({copy.map.wholeLevel})</span>}
                          </button>
                        </li>
                      ))}
                    </ul>
                  </div>
                </li>
              ))}
            </ul>
          )}
        </>
      )}
    </div>
  );
}
