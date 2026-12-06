// "Check here": the phone-first, one-task screen. Pick the space (search or
// the list by level), pick the work type, and the server decides and records
// the check; its decision is shown with reasons and required controls, then
// the air of the chosen space with "Report gas" (two steps: the button, then
// the gases on to the signature), and the systems locked out in it, each
// with "Report lost isolation" (two steps likewise). The
// UI decides nothing: when the live feed is not current the recorded verdict
// is shown grey "not current". Imports nothing of the 3D view, and the
// model and catalog come from the client cache when they are there.

import { useMutation } from "@tanstack/react-query";
import { ChevronRightIcon, SearchIcon } from "lucide-react";
import { useEffect, useId, useMemo, useRef, useState, type RefObject } from "react";
import { useParams, useSearchParams } from "react-router";

import { Button } from "@/components/ui/button";
import { Card } from "@/components/ui/card";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { cn } from "@/lib/utils";

import { api, apiPath, userMessage } from "../api/client";
import { isEventOf, type Decision, type Recorded } from "../api/events";
import {
  toRfc3339,
  useAreas,
  useCatalog,
  useGas,
  useIsolations,
  useModel,
  usePermits,
  useSiteName,
  type CertificateView,
  type SpaceView,
  type WorkTypeView,
} from "../api/queries";
import { hasSiteRole, useSite } from "../api/sites";
import { ErrorNotice, Notice } from "../app/Notice";
import { PageHeader } from "../app/PageHeader";
import { SOFT_CARD } from "../app/soft";
import { copy, localName } from "../copy";
import { DEMO } from "../demo/mode";
import { useLive, type Live } from "../live/LiveProvider";
import { groupByLevel, levelOf } from "../map/SpaceList";
import type { PhraseContext } from "../outcome/phrases";
import { reportable } from "../isolations/CertificateCard";
import { certificatesById, holdersText, systemNames, systemsLockedOutIn } from "../isolations/model";
import { ReportLost } from "../isolations/ReportLost";
import { AirHere } from "../gas/SpaceAtmosphere";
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

/** Each step's heading (focused when the step opens). */
const STEP_HEADING = "text-xl leading-tight font-extrabold tracking-[-0.02em] outline-none";

/** A space or work type to pick: a full-width row, 48 px or taller. */
const OPTION =
  "flex min-h-12 w-full items-center justify-between gap-3 px-4 py-3 text-left text-[0.9375rem] font-semibold outline-none hover:bg-tile focus-visible:bg-accent focus-visible:ring-[3px] focus-visible:ring-ring focus-visible:ring-inset";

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
  const siteName = useSiteName(site);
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
  const isolations = useIsolations(site);
  const gas = useGas(site);
  const siteQuery = useSite(site);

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
      systems: systemNames(isolations.data),
    };
  }, [workTypes, permits.data, areas.data, workType, isolations.data]);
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

  // Presentation only: which step shows, and when the answer is grey, is
  // decided above (and by greyReason), unchanged.
  return (
    <section className="mx-auto grid w-full max-w-xl gap-6" aria-labelledby="check-title">
      <PageHeader
        help="check"
        titleId="check-title"
        eyebrow={siteName}
        title={copy.check.title}
        subtitle={step === "space" ? (DEMO ? copy.check.introDemo : copy.check.intro) : undefined}
      />

      {(model.isPending || catalog.isPending) && <p className="text-sm text-muted-foreground">{copy.check.loading}</p>}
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
            <div className="grid gap-3">
              <p className="flex flex-wrap items-center gap-x-2 gap-y-1 text-sm">
                <span className="text-muted-foreground">{copy.check.space}: </span>
                <strong className="font-extrabold">{space.name}</strong>{" "}
                <Button type="button" variant="link" size="sm" className="h-11 min-w-11 px-2" onClick={() => pickSpace(null)}>
                  {copy.check.changeSpace}
                </Button>
              </p>
              <h2 ref={headingRef} tabIndex={-1} className={STEP_HEADING}>
                {copy.check.pickWork}
              </h2>
              {workTypes.length === 0 ? (
                <Notice>{copy.check.noWorkTypes}</Notice>
              ) : (
                <Card className={cn(SOFT_CARD, "gap-0 overflow-hidden py-0")}>
                  <ul className="divide-y divide-hairline">
                    {workTypes.map((w) => (
                      <li key={w.id}>
                        <button type="button" className={OPTION} onClick={() => run(space, w)}>
                          {workName(w)}
                          <ChevronRightIcon aria-hidden="true" className="size-4 shrink-0 text-muted-foreground" />
                        </button>
                      </li>
                    ))}
                  </ul>
                </Card>
              )}
            </div>
          )}

          {step === "result" && space !== undefined && workType !== undefined && (
            <div className="grid gap-3">
              <h2 ref={headingRef} tabIndex={-1} className={STEP_HEADING}>
                {copy.check.forWork(workName(workType))}
              </h2>
              {check.isPending && (
                <p className="text-sm font-semibold" role="status">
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
              {/* Full-width, 48 px buttons: phone targets. */}
              <div className="grid gap-2 sm:grid-cols-2">
                <Button type="button" className="h-12 font-bold" disabled={check.isPending} onClick={() => run(space, workType)}>
                  {copy.check.again}
                </Button>
                <Button type="button" variant="outline" className="h-12 font-bold" onClick={otherWork}>
                  {copy.check.otherWork}
                </Button>
              </div>
            </div>
          )}

          {/* After the answer: the verdict is the first thing a worker sees on a
              phone; the air here (and "Report gas") and the systems locked out
              here (and "Report lost isolation") follow. Each in one fixed
              place, so a report's signing survives refetches. */}
          {space !== undefined && (
            <AirHere
              site={site}
              gas={gas}
              space={space}
              spaces={spaces}
              member={hasSiteRole(siteQuery.data?.roles_of_caller)}
            />
          )}
          {space !== undefined && (
            <LockedOutHere
              site={site}
              isolations={isolations}
              space={space}
              spaces={spaces}
              member={hasSiteRole(siteQuery.data?.roles_of_caller)}
            />
          )}
        </>
      )}
    </section>
  );
}

/**
 * The systems locked out in the chosen space, and a way to report each
 * isolation lost. While the isolations are loading, or when they could not
 * be read, it says so: it never shows "nothing locked out" from no data.
 */
function LockedOutHere({
  site,
  isolations,
  space,
  spaces,
  member,
}: {
  site: string;
  isolations: ReturnType<typeof useIsolations>;
  space: SpaceView;
  spaces: readonly SpaceView[];
  member: boolean;
}) {
  const view = isolations.data;
  if (view === undefined) {
    if (isolations.isError) {
      return (
        <ErrorNotice
          message={`${copy.isolations.loadFailed} ${userMessage(isolations.error)}`}
          onRetry={() => void isolations.refetch()}
        />
      );
    }
    return <p className="text-sm text-muted-foreground">{copy.check.isolationsLoading}</p>;
  }
  const systems = systemsLockedOutIn(view, space.id, spaces);
  // Old data after a failed refetch: kept, with the failure shown, also when
  // the old data shows nothing locked out here (it may be out of date).
  const failed = isolations.isError ? (
    <ErrorNotice
      message={`${copy.isolations.loadFailed} ${userMessage(isolations.error)}`}
      onRetry={() => void isolations.refetch()}
    />
  ) : null;
  if (systems.length === 0) return failed;
  const certificates = certificatesById(view);
  // Each holding certificate once, though it may hold several systems here.
  const holders = [...new Set(systems.flatMap((s) => s.held_by))]
    .map((id) => certificates.get(id))
    .filter((c): c is CertificateView => c !== undefined);
  const anyLost = holders.some((c) => c.state === "lost");
  return (
    <Card role="region" aria-labelledby="check-locked-out" className={cn(SOFT_CARD, "gap-3 p-5")}>
      <h2 id="check-locked-out" className="text-base leading-tight font-extrabold tracking-[-0.02em]">
        {copy.check.lockedOutHere}
      </h2>
      <p className={cn("-mt-1 text-sm", anyLost ? "font-semibold" : "text-muted-foreground")}>
        {anyLost ? copy.check.lockedOutLostIntro : copy.check.lockedOutIntro}
      </p>
      {failed}
      <ul className="grid gap-2">
        {systems.map((s) => (
          // Locked out: an ink bar and weight, never a verdict colour.
          <li key={s.id} className="grid gap-0.5 rounded-xl border-l-4 border-l-foreground bg-tile px-3.5 py-2.5 text-sm">
            <p className="font-bold">{s.name}</p>
            <p>{copy.check.lockedOutUnder(holdersText(s.held_by, certificates))}</p>
          </li>
        ))}
      </ul>
      {/* Mounted for every holder (also once lost), so an open signing and its outcome survive the refetch. */}
      {member &&
        holders.map((c) => <ReportLost key={c.id} site={site} certificate={c.id} available={reportable(c)} />)}
    </Card>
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
  const searchId = useId();
  const [query, setQuery] = useState("");
  const all = useMemo(() => groupByLevel(spaces), [spaces]);
  const groups = all
    .map((g) => ({ ...g, spaces: g.spaces.filter((s) => matches(s, query)) }))
    .filter((g) => g.spaces.length > 0);

  return (
    <div className="grid gap-3">
      <h2 ref={headingRef} tabIndex={-1} className={STEP_HEADING}>
        {copy.check.pickSpace}
      </h2>
      {spaces.length === 0 ? (
        <Notice>{copy.check.noSpaces}</Notice>
      ) : (
        <>
          <div className="grid gap-2">
            <Label htmlFor={searchId}>{copy.check.search}</Label>
            <div className="relative">
              <SearchIcon
                aria-hidden="true"
                className="pointer-events-none absolute top-1/2 left-3 size-4 -translate-y-1/2 text-muted-foreground"
              />
              <Input
                id={searchId}
                type="search"
                value={query}
                autoComplete="off"
                className="h-11 bg-background pl-9"
                onChange={(e) => setQuery(e.target.value)}
              />
            </div>
          </div>
          {groups.length === 0 ? (
            <p className="text-sm text-muted-foreground" role="status">
              {copy.check.noMatch}
            </p>
          ) : (
            <ul className="grid gap-4">
              {groups.map((g) => (
                <li key={g.level ?? "other"}>
                  <div role="group" aria-labelledby={`check-level-${g.level ?? "other"}`} className="grid gap-2">
                    <h3
                      id={`check-level-${g.level ?? "other"}`}
                      className="px-1 text-xs font-bold tracking-[0.08em] text-muted-foreground uppercase"
                    >
                      {g.title}
                    </h3>
                    <Card className={cn(SOFT_CARD, "gap-0 overflow-hidden py-0")}>
                      <ul className="divide-y divide-hairline">
                        {g.spaces.map((s) => (
                          <li key={s.id}>
                            <button type="button" className={OPTION} onClick={() => onPick(s.id)}>
                              <span>
                                {s.name}
                                {s.level && (
                                  <span className="text-xs font-normal text-muted-foreground"> ({copy.map.wholeLevel})</span>
                                )}
                              </span>
                              <ChevronRightIcon aria-hidden="true" className="size-4 shrink-0 text-muted-foreground" />
                            </button>
                          </li>
                        ))}
                      </ul>
                    </Card>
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
