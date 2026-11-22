// One permit as the server holds it now: window, volume, holder, approval,
// controls, last decision (grey "not current" unless live), the override in
// effect, a pending handover, the actions the server allows, and the
// history from the site log.

import type { ReactNode } from "react";
import { Link, useParams } from "react-router";

import { userMessage } from "../api/client";
import { keys } from "../api/keys";
import { useCatalog, useMembers, useModel, usePermit, type PermitView } from "../api/queries";
import { ErrorNotice } from "../app/ErrorNotice";
import { paths } from "../app/paths";
import { copy, localName, stateName } from "../copy";
import { useShownCurrent } from "../live/LiveProvider";
import { Countdown } from "../override/Countdown";
import { OverrideAction } from "../override/OverrideDialog";
import { ActorName } from "../people/ActorName";
import { Verdict } from "../verdict/Verdict";
import { when } from "./format";
import { History } from "./History";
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

export function PermitDetail() {
  const { site = "", permit: id = "" } = useParams();
  const permit = usePermit(site, id);
  const permitCurrent = useShownCurrent(keys.permit(site, id));
  const catalog = useCatalog(site);
  const members = useMembers(site);
  const model = useModel(site);
  const p = permit.data;

  return (
    <section className="screen permit" aria-labelledby="permit-title">
      <p className="small">
        <Link to={paths.permits(site)}>{copy.permits.back}</Link>
      </p>
      <h1 id="permit-title">
        {copy.permits.colId} <span className="mono">{id}</span>
      </h1>

      {permit.isPending && <p className="muted">{copy.permits.loadingPermit}</p>}
      {permit.isError && (
        <ErrorNotice message={userMessage(permit.error)} onRetry={() => void permit.refetch()} />
      )}
      {permit.isError && p !== undefined && <p className="notice">{copy.permits.outOfDate}</p>}

      {p !== undefined && (
        <PermitBody
          p={p}
          // Old data (a failed or retried refetch, a slow one after an
          // invalidation): its decision is not current.
          current={permitCurrent}
          workTypeName={catalog.data?.work_types.find((w) => w.id === p.work_type)?.name}
          volume={describeVolume(p.volume, model.data?.spaces ?? [])}
        />
      )}
      {p !== undefined && (
        <PermitActions
          site={site}
          permit={p}
          catalog={catalog.data}
          members={members.data}
          // Old data after a failed refetch: no action is offered on it.
          stale={permit.status !== "success"}
        />
      )}
      {p !== undefined && <History site={site} permit={p.id} />}
    </section>
  );
}

function PermitBody({
  p,
  current,
  workTypeName,
  volume,
}: {
  p: PermitView;
  current: boolean;
  workTypeName: string | undefined;
  volume: string;
}) {
  const decision = p.last_decision ?? null;
  const ov = p.override ?? null;
  const handover = p.pending_handover ?? null;
  const ids = (name: string) => `permit-${name}`;

  return (
    <>
      <Section title={copy.permits.details} id={ids("details")}>
        <dl className="facts">
          <Fact label={copy.permits.state}>{stateName(p.state)}</Fact>
          <Fact label={copy.permits.permitType}>
            {localName(p.permit_type)} <span className="muted small mono">{p.permit_type}</span>
          </Fact>
          <Fact label={copy.permits.workType}>{workTypeName ?? localName(p.work_type)}</Fact>
          <Fact label={copy.permits.holder}>
            <ActorName id={p.holder} />
          </Fact>
          <Fact label={copy.permits.approved}>{p.approved ? copy.permits.yes : copy.permits.no}</Fact>
          <Fact label={copy.permits.window}>
            {copy.permits.windowRange(
              when(p.window.start),
              p.window.end === undefined || p.window.end === null ? copy.permits.openEnded : when(p.window.end),
            )}
          </Fact>
          <Fact label={copy.permits.volume}>{volume}</Fact>
        </dl>
      </Section>

      {ov !== null && (
        <Section title={copy.permits.overrideTitle} id={ids("override")} className="permit__override">
          <dl className="facts">
            <Fact label={copy.permits.overrideBy}>
              <ActorName id={ov.by} />
            </Fact>
            <Fact label={copy.permits.overrideCategory}>{ov.category}</Fact>
            <Fact label={copy.permits.overrideReason}>{ov.reason}</Fact>
            <Fact label={copy.permits.overrideExpires}>
              <time dateTime={ov.expires_at}>{when(ov.expires_at)}</time>
            </Fact>
          </dl>
          <Countdown expiresAt={ov.expires_at} current={current} />
          <p className="small">{copy.permits.overrideFrom(ov.from)}</p>
        </Section>
      )}
      <OverrideAction permit={p} />

      {handover !== null && (
        <Section title={copy.permits.handoverTitle} id={ids("handover")}>
          <p>
            {copy.permits.handoverText} <ActorName id={handover.to} /> {copy.permits.handoverBy}{" "}
            <ActorName id={handover.offered_by} /> {copy.permits.handoverAt}{" "}
            <time dateTime={handover.offered_at}>{when(handover.offered_at)}</time>
          </p>
        </Section>
      )}

      <Section title={copy.permits.controls} id={ids("controls")}>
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
                      <>, {copy.permits.validUntil(when(c.valid_until))}</>
                    )}
                  </span>
                )}
              </li>
            ))}
          </ul>
        )}
      </Section>

      <Section title={copy.permits.lastDecision} id={ids("decision")}>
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
            <p className="muted small">{copy.decision.evaluatedAt(when(decision.evaluated_at))}</p>
          </>
        )}
      </Section>
    </>
  );
}
