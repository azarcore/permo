// One permit as the server holds it now, in two columns beside the queue:
// the permit (tag with its step bar, where and when, controls with the gas
// test evidence of each space of the work, last decision, history) and its
// context (who it waits on with the actions, the isolation of each system it
// names, "Right now in this room", the override in effect with its
// countdown or why it is refused, a pending handover). On a phone the permit is its own page and the columns
// stack.
//
// Safety colours in this file: only the "Right now" verdict line and the
// emergency override block (theme.guard.test.ts).

import { CheckIcon, ChevronLeftIcon, MinusIcon } from "lucide-react";
import type { ReactNode } from "react";
import { Link, useLocation } from "react-router";

import { Button } from "@/components/ui/button";
import { Card } from "@/components/ui/card";
import { cn } from "@/lib/utils";

import { userMessage } from "../api/client";
import { keys } from "../api/keys";
import {
  NOW,
  useCatalog,
  useMembers,
  useModel,
  usePeople,
  usePermit,
  useVerdictMap,
  type PermitView,
  type SpaceView,
} from "../api/queries";
import { useSite } from "../api/sites";
import { ErrorNotice } from "../app/Notice";
import { paths } from "../app/paths";
import { useNow } from "../app/useNow";
import { IdPill, SOFT_CARD } from "../app/soft";
import { copy, localName, roleLabel } from "../copy";
import { passExpired } from "../gas/model";
import { WhyLink } from "../help/WhyLink";
import { useShownCurrent } from "../live/LiveProvider";
import { VERDICT_GLYPH, VERDICT_ICON, VERDICT_LINE } from "../map/AnswerPanel";
import { roomsOverlapping } from "../map/plan";
import { Countdown } from "../override/Countdown";
import { OverrideAction } from "../override/OverrideDialog";
import { ActorName, actorLabel } from "../people/ActorName";
import { useRecheckAtLapse } from "../people/model";
import { Verdict, shownVerdict } from "../verdict/Verdict";
import { DayBar } from "./DayBar";
import { whenShort } from "./format";
import { History, usePermitHistory } from "./History";
import {
  isWaitingOnCaller,
  lifecycle,
  permitTitle,
  reachedActive,
  skippedByOverride,
  STEPS,
  stepStatuses,
  waitingOn,
  type StepStatus,
} from "./lifecycle";
import { PermitActions } from "./PermitActions";
import { PermitIsolation } from "./PermitIsolation";
import { PermitTitleLevel, SectionCard, usePermitHeading } from "./section";
import { describeVolume } from "./VolumePicker";

function Fact({ label, children }: { label: string; children: ReactNode }) {
  return (
    <div className="grid gap-1 sm:grid-cols-[7rem_minmax(0,1fr)] sm:gap-4">
      <dt className="text-sm text-muted-foreground">{label}</dt>
      <dd className="min-w-0 text-sm break-words">{children}</dd>
    </div>
  );
}

export function PermitDetail({
  site,
  id,
  phone,
}: {
  site: string;
  id: string;
  phone: boolean;
}) {
  return (
    <PermitTitleLevel level={phone ? 1 : 2}>
      <Permit site={site} id={id} phone={phone} />
    </PermitTitleLevel>
  );
}

function Permit({
  site,
  id,
  phone,
}: {
  site: string;
  id: string;
  phone: boolean;
}) {
  const { search } = useLocation();
  const permit = usePermit(site, id);
  const permitCurrent = useShownCurrent(keys.permit(site, id));
  const catalog = useCatalog(site);
  const members = useMembers(site);
  const model = useModel(site);
  const siteQuery = useSite(site);
  // A course running out changes which steps the server offers or refuses
  // (`allowed_transitions`, `blocked`): the permit is re-read at that moment.
  const people = usePeople(site);
  useRecheckAtLapse(site, people.data);
  const Title = usePermitHeading(0);
  const p = permit.data;
  // The step bar's Active step: done on the Closed step only when the permit
  // is known to have run (its recorded outcomes, the same read as History).
  const { history } = usePermitHistory(site, id);
  const events = history.data?.rows.map((r) => r.event) ?? [];
  const ran =
    p !== undefined && reachedActive(p.state, p.approved, events, p.id);
  const spaces = model.data?.spaces ?? [];
  const rooms = p === undefined ? [] : roomsOverlapping(p.volume, spaces);
  const workTypeName =
    p === undefined
      ? undefined
      : (catalog.data?.work_types.find((w) => w.id === p.work_type)?.name ??
        localName(p.work_type));
  const title =
    p === undefined || workTypeName === undefined
      ? `${copy.permits.colId} ${id}`
      : permitTitle(workTypeName, rooms, p.id);

  return (
    <section
      className="@container grid min-w-0 gap-4"
      aria-labelledby="permit-title"
    >
      {phone && (
        <Button
          asChild
          variant="ghost"
          size="sm"
          className="-ml-2 w-fit text-muted-foreground"
        >
          <Link to={{ pathname: paths.permits(site), search }}>
            <ChevronLeftIcon aria-hidden="true" />
            {copy.permits.back}
          </Link>
        </Button>
      )}
      {/* Narrow: tag, context, the rest. Wide: the context is its own column. */}
      <div className="grid items-start gap-4 @3xl:grid-cols-[minmax(0,1fr)_19rem] @3xl:grid-rows-[auto_1fr]">
        <Card
          className={cn(
            SOFT_CARD,
            "min-w-0 gap-4 p-5 md:p-6 @3xl:col-start-1 @3xl:row-start-1",
          )}
        >
          <header className="grid justify-items-start gap-2">
            <IdPill id={id} />
            <Title
              id="permit-title"
              className="text-2xl leading-tight font-extrabold tracking-[-0.02em] text-balance"
            >
              {title}
            </Title>
            {p !== undefined && !members.isPending && (
              <p className="text-sm text-muted-foreground">
                {copy.permits.heldBy(actorLabel(members.data, p.holder))}
              </p>
            )}
          </header>
          {permit.isPending && (
            <p className="text-sm text-muted-foreground">
              {copy.permits.loadingPermit}
            </p>
          )}
          {permit.isError && (
            <ErrorNotice
              message={userMessage(permit.error)}
              onRetry={() => void permit.refetch()}
            />
          )}
          {permit.isError && p !== undefined && (
            <p className="rounded-xl bg-tile px-3.5 py-2.5 text-sm font-semibold">
              {copy.permits.outOfDate}
            </p>
          )}
          {p !== undefined && (
            <StepBar state={p.state} approved={p.approved} ran={ran} />
          )}
        </Card>

        {p !== undefined && (
          <div className="grid min-w-0 gap-4 @3xl:col-start-2 @3xl:row-span-2 @3xl:row-start-1">
            <SectionCard title={copy.permits.waitingOn} id="permit-waiting">
              <WaitingLine
                p={p}
                callerRoles={siteQuery.data?.roles_of_caller ?? []}
                catalog={catalog.data}
                stale={permit.status !== "success"}
              />
              <PermitActions
                site={site}
                permit={p}
                catalog={catalog.data}
                members={members.data}
                // Old data after a failed refetch: no action is offered on it.
                stale={permit.status !== "success"}
              />
            </SectionCard>
            <PermitIsolation
              site={site}
              permit={p}
              stale={permit.status !== "success"}
            />
            {rooms[0] !== undefined && (
              <RightNow site={site} p={p} room={rooms[0]} />
            )}
            <SideBlocks site={site} p={p} current={permitCurrent} />
          </div>
        )}

        {p !== undefined && (
          <div className="grid min-w-0 gap-4 @3xl:col-start-1 @3xl:row-start-2">
            <PermitFacts p={p} rooms={rooms} spaces={spaces} />
            <Controls p={p} spaces={spaces} />
            <LastDecision
              p={p}
              // Old data (a failed or retried refetch, a slow one after an
              // invalidation): its decision is not current.
              current={permitCurrent}
            />
            <History site={site} permit={p.id} />
          </div>
        )}
      </div>
    </section>
  );
}

/** The dot of a step: done, now, not yet or skipped (never a safety colour). */
const STEP_DOT: Record<StepStatus, string> = {
  done: "border-primary bg-primary text-primary-foreground",
  current: "border-primary bg-background text-primary ring-4 ring-primary/15",
  todo: "border-border bg-background text-muted-foreground",
  skipped:
    "border-dashed border-muted-foreground/60 bg-muted text-muted-foreground",
};

/** The line from a step to the next: solid once passed. */
const STEP_LINE: Record<StepStatus, string> = {
  done: "bg-primary",
  current: "bg-border",
  todo: "bg-border",
  skipped: "bg-border",
};

function StepBar({
  state,
  approved,
  ran,
}: {
  state: string;
  approved: boolean;
  ran: boolean;
}) {
  const { step, mark } = lifecycle(state);
  const statuses = stepStatuses(state, approved, ran);
  return (
    <>
      <ol className="grid grid-cols-4 gap-2" aria-label={copy.permits.progress}>
        {STEPS.map((name, i) => {
          const status = statuses[i] ?? "todo";
          const skipped = status === "skipped";
          const marked = name === step && mark !== null;
          const text = `${copy.permits.steps[name]}${
            skipped
              ? `: ${skippedByOverride(state, ran) ? copy.permits.skippedMark : copy.permits.notApprovedMark}`
              : marked
                ? `: ${copy.permits.marks[mark]}`
                : ""
          }`;
          const last = i === STEPS.length - 1;
          return (
            <li
              key={name}
              className="relative grid min-w-0 justify-items-start gap-2"
              data-step-state={status}
              aria-current={status === "current" ? "step" : undefined}
            >
              {!last && (
                <span
                  aria-hidden="true"
                  className={cn(
                    "absolute top-3 left-8 h-0.5 w-[calc(100%-2rem)] rounded-full",
                    STEP_LINE[status],
                  )}
                />
              )}
              <span
                aria-hidden="true"
                className={cn(
                  "relative grid size-6 place-items-center rounded-full border-2 text-[0.6875rem] font-semibold",
                  STEP_DOT[status],
                )}
              >
                {status === "done" ? (
                  <CheckIcon className="size-3.5" strokeWidth={3} />
                ) : skipped ? (
                  <MinusIcon className="size-3.5" strokeWidth={3} />
                ) : (
                  i + 1
                )}
              </span>
              <span
                className={cn(
                  "text-xs leading-snug font-semibold break-words sm:text-sm",
                  status === "current"
                    ? "text-foreground"
                    : "text-muted-foreground",
                  status === "current" && "font-extrabold",
                  skipped && "line-through decoration-1",
                  // A side state is a plain mark on its step, not a verdict colour.
                  marked && "underline decoration-dashed underline-offset-4",
                )}
              >
                {text}
              </span>
              <span className="sr-only">
                {" "}
                ({copy.permits.stepState[status]})
              </span>
            </li>
          );
        })}
      </ol>
      {step === null && (
        <p className="text-sm text-muted-foreground">
          {copy.permits.unknownState}:{" "}
          <span className="font-mono">{state}</span>
        </p>
      )}
    </>
  );
}

function PermitFacts({
  p,
  rooms,
  spaces,
}: {
  p: PermitView;
  rooms: readonly SpaceView[];
  spaces: readonly SpaceView[];
}) {
  const end = p.window.end;
  const hasEnd = end !== undefined && end !== null;
  return (
    <SectionCard title={copy.permits.details} id="permit-details">
      <dl className="grid gap-4">
        {!p.approved && (
          <Fact label={copy.permits.approvedLabel}>
            {copy.permits.approvedNo}
          </Fact>
        )}
        <Fact label={copy.permits.where}>
          <p>
            {rooms.length === 0
              ? copy.permits.outsideRooms
              : copy.permits.overlaps(rooms.map((r) => r.name).join(", "))}
          </p>
          <details className="group mt-1">
            <summary className="w-fit cursor-pointer text-sm font-medium text-primary underline-offset-4 hover:underline">
              {copy.permits.exactVolume}
            </summary>
            <p className="mt-1 text-xs text-muted-foreground">
              {describeVolume(p.volume, spaces)}
            </p>
          </details>
        </Fact>
        <Fact label={copy.permits.whenLabel}>
          <p>
            {hasEnd
              ? copy.permits.windowText(
                  whenShort(p.window.start),
                  whenShort(end),
                )
              : copy.permits.windowFrom(whenShort(p.window.start))}
          </p>
          {hasEnd && <DayBar start={p.window.start} end={end} />}
        </Fact>
      </dl>
    </SectionCard>
  );
}

function WaitingLine({
  p,
  callerRoles,
  catalog,
  stale,
}: {
  p: PermitView;
  callerRoles: readonly string[];
  catalog: ReturnType<typeof useCatalog>["data"];
  /** Old data: PermitActions offers no action on it, so the line must not promise one. */
  stale: boolean;
}) {
  const w =
    catalog === undefined
      ? isWaitingOnCaller(p)
        ? ({ kind: "you", roles: [...callerRoles] } as const)
        : ({ kind: "nothing" } as const)
      : waitingOn(p, callerRoles, catalog);
  return (
    <p
      className={cn(
        "text-sm",
        w.kind === "you" && !stale ? "font-semibold" : "text-muted-foreground",
      )}
    >
      {w.kind === "you"
        ? stale
          ? copy.permits.actionsOff
          : copy.permits.waitingYou(w.roles.map(roleLabel).join(", "))
        : copy.permits.waitingNothing}
    </p>
  );
}

/** The verdict for the permit's first overlapped room now, grey unless current. */
function RightNow({
  site,
  p,
  room,
}: {
  site: string;
  p: PermitView;
  room: SpaceView;
}) {
  const map = useVerdictMap(site, p.work_type, NOW);
  const mapCurrent = useShownCurrent(
    keys.verdictMap(site, { workType: p.work_type, start: NOW }),
  );
  // A failed refetch keeps old data: only a successful last fetch is shown.
  const data = map.status === "success" ? map.data : undefined;
  const decision = data?.find((v) => v.space === room.id)?.decision;
  const shown = shownVerdict(
    decision?.verdict,
    mapCurrent && data !== undefined,
  );
  const a = copy.answer.verdict;
  return (
    <SectionCard title={copy.permits.rightNow} id="permit-room">
      <p className="-mt-1 text-sm text-muted-foreground">{room.name}</p>
      {/* answer__verdict--<shown> is a test hook; the colours are the map's answer line. */}
      <p
        className={cn(
          `answer__verdict answer__verdict--${shown}`,
          "flex items-center gap-3 rounded-xl border-0 border-l-[6px] px-3.5 py-3 text-lg leading-tight font-extrabold tracking-[-0.01em] text-foreground",
          VERDICT_LINE[shown],
        )}
        aria-live="polite"
        aria-atomic="true"
      >
        <span
          className={cn(
            "grid size-7 shrink-0 place-items-center rounded-full text-sm leading-none font-bold",
            VERDICT_ICON[shown],
          )}
          aria-hidden="true"
        >
          {VERDICT_GLYPH[shown]}
        </span>
        <span>{a[shown]}</span>
      </p>
    </SectionCard>
  );
}

function SideBlocks({ site, p, current }: { site: string; p: PermitView; current: boolean }) {
  const ov = p.override ?? null;
  const handover = p.pending_handover ?? null;
  return (
    <>
      {ov !== null && (
        // The emergency override: the one non-verdict use of a safety colour
        // (with the word "emergency", never colour alone). permit__override
        // is a test hook.
        <SectionCard
          title={copy.permits.overrideTitle}
          id="permit-override"
          className="permit__override border-2 border-l-8 border-emergency"
          titleClassName="text-emergency"
        >
          <dl className="grid gap-3">
            <Fact label={copy.permits.overrideBy}>
              <ActorName id={ov.by} />
            </Fact>
            <Fact label={copy.permits.overrideCategory}>{ov.category}</Fact>
            <Fact label={copy.permits.overrideReason}>{ov.reason}</Fact>
            <Fact label={copy.permits.overrideExpires}>
              <time dateTime={ov.expires_at}>{whenShort(ov.expires_at)}</time>
            </Fact>
          </dl>
          <Countdown expiresAt={ov.expires_at} current={current} />
          <p className="text-xs text-muted-foreground">
            {copy.permits.overrideFrom(ov.from)}
          </p>
        </SectionCard>
      )}
      <OverrideAction permit={p} />
      {!p.can_override &&
        p.override_blocked != null &&
        p.override_blocked !== "" && (
          // Where the override button would be: why the server refuses it
          // (gas, unsafe air, lockout, isolation). Ink, not a safety colour.
          <Card className={cn(SOFT_CARD, "flex-row items-start justify-between gap-2 p-5")}>
            <p className="border-l-4 border-foreground pl-2 text-sm font-semibold">
              {copy.permits.overrideBlocked(p.override_blocked)}
            </p>
            <WhyLink
              site={site}
              helpKey="override-blocked"
              facts={[copy.permits.overrideBlocked(p.override_blocked)]}
            />
          </Card>
        )}

      {handover !== null && (
        <SectionCard title={copy.permits.handoverTitle} id="permit-handover">
          <p className="text-sm">
            {copy.permits.handoverText} <ActorName id={handover.to} />{" "}
            {copy.permits.handoverBy} <ActorName id={handover.offered_by} />{" "}
            {copy.permits.handoverAt}{" "}
            <time dateTime={handover.offered_at}>
              {whenShort(handover.offered_at)}
            </time>
          </p>
        </SectionCard>
      )}
    </>
  );
}

function Controls({
  p,
  spaces,
}: {
  p: PermitView;
  spaces: readonly SpaceView[];
}) {
  const spaceName = (id: string) => spaces.find((s) => s.id === id)?.name ?? id;
  // The server judged the evidence when it answered; a pass that has run
  // out since is shown as not covering (no event refreshes the view).
  const now = useNow();
  return (
    <SectionCard title={copy.permits.controls} id="permit-controls">
      {p.controls.length === 0 ? (
        <p className="text-sm text-muted-foreground">
          {copy.permits.noControls}
        </p>
      ) : (
        <ul className="grid gap-2.5">
          {p.controls.map((c) => {
            const confirmed =
              c.confirmed_by !== undefined && c.confirmed_by !== null;
            const evidence = c.evidence ?? null;
            if (evidence !== null) {
              // Confirmed by gas tests: each space of the work, covered until
              // when by which test, or not covered (an ink bar, not a colour).
              const covered = evidence.covered.filter(
                (s) => !passExpired(s.until, now),
              );
              const missing = [
                ...evidence.missing,
                ...evidence.covered
                  .filter((s) => passExpired(s.until, now))
                  .map((s) => s.space),
              ].sort();
              return (
                <li key={c.kind} className="grid gap-1 text-sm">
                  <span className="w-fit rounded-lg bg-tile px-2 py-0.5 font-mono text-xs font-bold">
                    {c.kind}
                  </span>
                  <ul className="grid gap-1">
                    {covered.map((s) => (
                      <li key={s.space}>
                        {copy.permits.evidenceCovered(
                          spaceName(s.space),
                          whenShort(s.until),
                          s.test,
                        )}
                      </li>
                    ))}
                    {missing.length > 0 && (
                      <li className="border-l-4 border-foreground pl-2 font-semibold">
                        {copy.permits.evidenceMissing(
                          missing.map(spaceName).join(", "),
                        )}
                      </li>
                    )}
                    {evidence.outside && (
                      <li className="border-l-4 border-foreground pl-2 font-semibold">
                        {copy.permits.evidenceOutside}
                      </li>
                    )}
                  </ul>
                </li>
              );
            }
            return (
              <li
                key={c.kind}
                className="flex flex-wrap items-baseline gap-x-2 gap-y-1 text-sm"
              >
                <span className="rounded-lg bg-tile px-2 py-0.5 font-mono text-xs font-bold">
                  {c.kind}
                </span>
                {!confirmed ? (
                  <span className="text-muted-foreground">
                    {copy.permits.notConfirmed}
                  </span>
                ) : (
                  <span>
                    {copy.permits.confirmedBy}{" "}
                    <ActorName id={c.confirmed_by as string} />
                    {c.valid_until !== undefined && c.valid_until !== null && (
                      <>, {copy.permits.validUntil(whenShort(c.valid_until))}</>
                    )}
                  </span>
                )}
              </li>
            );
          })}
        </ul>
      )}
    </SectionCard>
  );
}

function LastDecision({ p, current }: { p: PermitView; current: boolean }) {
  const decision = p.last_decision ?? null;
  return (
    <SectionCard title={copy.permits.lastDecision} id="permit-decision">
      {decision === null ? (
        <p className="text-sm text-muted-foreground">
          {copy.permits.noDecision}
        </p>
      ) : (
        <>
          <p aria-live="polite" aria-atomic="true">
            <Verdict value={decision.verdict} current={current} size="large" />
          </p>
          {!current && (
            <p className="text-sm font-semibold">{copy.decision.notCurrent}</p>
          )}
          {decision.reasons.length === 0 ? (
            <p className="text-sm text-muted-foreground">
              {copy.decision.noReasons}
            </p>
          ) : (
            <ul className="grid gap-2">
              {decision.reasons.map((r, i) => (
                <li key={`${r.code}-${i}`} className="grid gap-0.5">
                  <p className="text-sm font-medium">{r.message}</p>
                  <p className="text-xs text-muted-foreground">
                    {copy.decision.source}:{" "}
                    <span className="font-mono">{r.source}</span>
                  </p>
                </li>
              ))}
            </ul>
          )}
          {decision.controls.length > 0 && (
            <p className="text-sm">
              {copy.decision.controls}:{" "}
              {decision.controls.map((c, i) => (
                <span key={`${c.kind}-${i}`} className="font-mono text-xs">
                  {i > 0 && ", "}
                  {c.kind}
                </span>
              ))}
            </p>
          )}
          <p className="text-xs text-muted-foreground">
            {copy.decision.evaluatedAt(whenShort(decision.evaluated_at))}
          </p>
        </>
      )}
    </SectionCard>
  );
}
