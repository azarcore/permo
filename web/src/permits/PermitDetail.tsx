// One permit as the server holds it now: window, volume, holder, approval,
// controls, last decision (grey "not current" unless live), the override in
// effect, a pending handover, the actions the server allows, and the
// history from the site log.

import type { ReactNode } from "react";
import { Link, useParams } from "react-router";

import { userMessage } from "../api/client";
import { keys } from "../api/keys";
import {
  NOW,
  useCatalog,
  useMembers,
  useModel,
  usePermit,
  useVerdictMap,
  type PermitView,
  type SpaceView,
} from "../api/queries";
import { useSite } from "../api/sites";
import { ErrorNotice } from "../app/ErrorNotice";
import { paths } from "../app/paths";
import { copy, localName, roleLabel } from "../copy";
import { useShownCurrent } from "../live/LiveProvider";
import { Countdown } from "../override/Countdown";
import { OverrideAction } from "../override/OverrideDialog";
import { ActorName, actorLabel } from "../people/ActorName";
import { roomsOverlapping } from "../map/plan";
import { Verdict, shownVerdict } from "../verdict/Verdict";
import { DayBar } from "./DayBar";
import { whenShort } from "./format";
import { History } from "./History";
import { lifecycle, permitTitle, STEPS, waitingOn } from "./lifecycle";
import { PermitActions } from "./PermitActions";
import { describeVolume } from "./VolumePicker";

function Section({ title, id, className, children }: { title: string; id: string; className?: string; children: ReactNode }) {
  return (
    <section className={`permit__section${className === undefined ? "" : ` ${className}`}`} aria-labelledby={id}>
      <h2 id={id}>{title}</h2>
      {children}
    </section>
  );
}

function Fact({ label, children }: { label: string; children: ReactNode }) {
  return (
    <div className="facts__row">
      <dt>{label}</dt>
      <dd>{children}</dd>
    </div>
  );
}

const ICONS = { green: "✓", conditional: "!", red: "✕", unknown: "?" } as const;

export function PermitDetail() {
  const { site = "", permit: id = "" } = useParams();
  const permit = usePermit(site, id);
  const permitCurrent = useShownCurrent(keys.permit(site, id));
  const catalog = useCatalog(site);
  const members = useMembers(site);
  const model = useModel(site);
  const siteQuery = useSite(site);
  const p = permit.data;
  const spaces = model.data?.spaces ?? [];
  const rooms = p === undefined ? [] : roomsOverlapping(p.volume, spaces);
  const workTypeName =
    p === undefined ? undefined : (catalog.data?.work_types.find((w) => w.id === p.work_type)?.name ?? localName(p.work_type));
  const title =
    p === undefined || workTypeName === undefined
      ? `${copy.permits.colId} ${id}`
      : permitTitle(workTypeName, rooms, p.id);

  return (
    <section className="screen permit" aria-labelledby="permit-title">
      <p className="small">
        <Link to={paths.permits(site)}>{copy.permits.back}</Link>
      </p>
      <header className="tag">
        <p className="tag__id mono">{id}</p>
        <h1 id="permit-title" className="tag__title">
          {title}
        </h1>
        {p !== undefined && !members.isPending && (
          <p className="tag__by muted">{copy.permits.heldBy(actorLabel(members.data, p.holder))}</p>
        )}
      </header>

      {permit.isPending && <p className="muted">{copy.permits.loadingPermit}</p>}
      {permit.isError && (
        <ErrorNotice message={userMessage(permit.error)} onRetry={() => void permit.refetch()} />
      )}
      {permit.isError && p !== undefined && <p className="notice">{copy.permits.outOfDate}</p>}

      {p !== undefined && (
        <div className="permit__layout">
          <div className="permit__main">
            <StepBar state={p.state} approved={p.approved} />
            <PermitFacts p={p} rooms={rooms} spaces={spaces} />
            <Controls p={p} />
            <LastDecision
              p={p}
              // Old data (a failed or retried refetch, a slow one after an
              // invalidation): its decision is not current.
              current={permitCurrent}
            />
            <History site={site} permit={p.id} />
          </div>
          <div className="permit__side">
            <section className="permit__section permit__waiting" aria-labelledby="permit-waiting">
              <h2 id="permit-waiting">{copy.permits.waitingOn}</h2>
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
            </section>
            <SideBlocks p={p} current={permitCurrent} />
            {rooms[0] !== undefined && <RightNow site={site} p={p} room={rooms[0]} />}
          </div>
        </div>
      )}
    </section>
  );
}

function StepBar({ state, approved }: { state: string; approved: boolean }) {
  const { step, mark } = lifecycle(state);
  const at = step === null ? -1 : STEPS.indexOf(step);
  return (
    <>
      <ol className="steps" aria-label={copy.permits.progress}>
        {STEPS.map((name, i) => {
          // Overridden straight from requested: the permit was never approved.
          const skipped = name === "approved" && !approved && step === "active";
          const status = skipped ? "skipped" : i < at ? "done" : i === at ? "current" : "todo";
          const text = `${copy.permits.steps[name]}${
            skipped
              ? `: ${copy.permits.skippedMark}`
              : name === step && mark !== null
                ? `: ${copy.permits.marks[mark]}`
                : ""
          }`;
          return (
            <li
              key={name}
              className={`steps__step steps__step--${status}${name === step && mark !== null ? " steps__step--marked" : ""}`}
              data-step-state={status}
              aria-current={status === "current" ? "step" : undefined}
            >
              <span className="steps__label">{text}</span>
              <span className="visually-hidden"> ({copy.permits.stepState[status]})</span>
            </li>
          );
        })}
      </ol>
      {step === null && (
        <p className="muted small">
          {copy.permits.unknownState}: <span className="mono">{state}</span>
        </p>
      )}
    </>
  );
}

function PermitFacts({ p, rooms, spaces }: { p: PermitView; rooms: readonly SpaceView[]; spaces: readonly SpaceView[] }) {
  const end = p.window.end;
  const hasEnd = end !== undefined && end !== null;
  return (
    <section className="permit__section" aria-label={copy.permits.details}>
      <dl className="facts">
        {!p.approved && <Fact label={copy.permits.approvedLabel}>{copy.permits.approvedNo}</Fact>}
        <Fact label={copy.permits.where}>
          <p className="facts__line">
            {rooms.length === 0
              ? copy.permits.outsideRooms
              : copy.permits.overlaps(rooms.map((r) => r.name).join(", "))}
          </p>
          <details className="facts__exact">
            <summary>{copy.permits.exactVolume}</summary>
            <p className="small">{describeVolume(p.volume, spaces)}</p>
          </details>
        </Fact>
        <Fact label={copy.permits.whenLabel}>
          <p className="facts__line">
            {hasEnd
              ? copy.permits.windowText(whenShort(p.window.start), whenShort(end))
              : copy.permits.windowFrom(whenShort(p.window.start))}
          </p>
          {hasEnd && <DayBar start={p.window.start} end={end} />}
        </Fact>
      </dl>
    </section>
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
      ? p.allowed_transitions.length > 0 || p.can_confirm.length > 0
        ? ({ kind: "you", roles: [...callerRoles] } as const)
        : ({ kind: "nothing" } as const)
      : waitingOn(p, callerRoles, catalog);
  return (
    <p className="permit__waiting-line">
      {w.kind === "you"
        ? stale
          ? copy.permits.actionsOff
          : copy.permits.waitingYou(w.roles.map(roleLabel).join(", "))
        : copy.permits.waitingNothing}
    </p>
  );
}

/** The verdict for the permit's first overlapped room now, grey unless current. */
function RightNow({ site, p, room }: { site: string; p: PermitView; room: SpaceView }) {
  const map = useVerdictMap(site, p.work_type, NOW);
  const mapCurrent = useShownCurrent(keys.verdictMap(site, { workType: p.work_type, start: NOW }));
  // A failed refetch keeps old data: only a successful last fetch is shown.
  const data = map.status === "success" ? map.data : undefined;
  const decision = data?.find((v) => v.space === room.id)?.decision;
  const shown = shownVerdict(decision?.verdict, mapCurrent && data !== undefined);
  const a = copy.answer.verdict;
  return (
    <section className="permit__section permit__room" aria-labelledby="permit-room">
      <h2 id="permit-room">{copy.permits.rightNow}</h2>
      <p className="permit__room-name">{room.name}</p>
      <p className={`answer__verdict answer__verdict--${shown}`} aria-live="polite" aria-atomic="true">
        <span className="answer__icon" aria-hidden="true">
          {ICONS[shown]}
        </span>
        <span className="answer__word">{a[shown]}</span>
      </p>
    </section>
  );
}

function SideBlocks({ p, current }: { p: PermitView; current: boolean }) {
  const ov = p.override ?? null;
  const handover = p.pending_handover ?? null;
  return (
    <>
      {ov !== null && (
        <Section title={copy.permits.overrideTitle} id="permit-override" className="permit__override">
          <dl className="facts">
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
          <p className="small">{copy.permits.overrideFrom(ov.from)}</p>
        </Section>
      )}
      <OverrideAction permit={p} />

      {handover !== null && (
        <Section title={copy.permits.handoverTitle} id="permit-handover">
          <p>
            {copy.permits.handoverText} <ActorName id={handover.to} /> {copy.permits.handoverBy}{" "}
            <ActorName id={handover.offered_by} /> {copy.permits.handoverAt}{" "}
            <time dateTime={handover.offered_at}>{whenShort(handover.offered_at)}</time>
          </p>
        </Section>
      )}
    </>
  );
}

function Controls({ p }: { p: PermitView }) {
  return (
    <Section title={copy.permits.controls} id="permit-controls">
      {p.controls.length === 0 ? (
        <p className="muted">{copy.permits.noControls}</p>
      ) : (
        <ul className="permit__controls">
          {p.controls.map((c) => (
            <li key={c.kind}>
              <span className="mono">{c.kind}</span>
              {": "}
              {c.confirmed_by === undefined || c.confirmed_by === null ? (
                <span>{copy.permits.notConfirmed}</span>
              ) : (
                <span>
                  {copy.permits.confirmedBy} <ActorName id={c.confirmed_by} />
                  {c.valid_until !== undefined && c.valid_until !== null && (
                    <>, {copy.permits.validUntil(whenShort(c.valid_until))}</>
                  )}
                </span>
              )}
            </li>
          ))}
        </ul>
      )}
    </Section>
  );
}

function LastDecision({ p, current }: { p: PermitView; current: boolean }) {
  const decision = p.last_decision ?? null;
  return (
    <Section title={copy.permits.lastDecision} id="permit-decision">
      {decision === null ? (
        <p className="muted">{copy.permits.noDecision}</p>
      ) : (
        <>
          <p className="decision__verdict" aria-live="polite" aria-atomic="true">
            <Verdict value={decision.verdict} current={current} size="large" />
          </p>
          {!current && <p className="decision__stale small">{copy.decision.notCurrent}</p>}
          {decision.reasons.length === 0 ? (
            <p className="muted">{copy.decision.noReasons}</p>
          ) : (
            <ul className="decision__reasons">
              {decision.reasons.map((r, i) => (
                <li key={`${r.code}-${i}`}>
                  <p className="decision__message">{r.message}</p>
                  <p className="muted small">
                    {copy.decision.source}: <span className="mono">{r.source}</span>
                  </p>
                </li>
              ))}
            </ul>
          )}
          {decision.controls.length > 0 && (
            <p>
              {copy.decision.controls}:{" "}
              {decision.controls.map((c, i) => (
                <span key={`${c.kind}-${i}`} className="mono">
                  {i > 0 && ", "}
                  {c.kind}
                </span>
              ))}
            </p>
          )}
          <p className="muted small">{copy.decision.evaluatedAt(whenShort(decision.evaluated_at))}</p>
        </>
      )}
    </Section>
  );
}
