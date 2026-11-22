// "Why is this red": the server's decision for one space — verdict,
// reasons (message and source), required controls and the permits involved
// (each reason's `related` activities; `permit:<id>` links to the permit).
// Shown as the server sent it; nothing here is inferred by the UI.

import { Link, useParams } from "react-router";

import type { Decision } from "../api/events";
import type { SpaceView } from "../api/queries";
import { paths } from "../app/paths";
import { copy } from "../copy";
import { Verdict } from "../verdict/Verdict";

/** Reasons name the activities involved; a permit is `permit:<id>`. */
const PERMIT_REF = "permit:";

function when(t: string): string {
  const d = new Date(t);
  return Number.isNaN(d.getTime()) ? t : d.toLocaleString();
}

export function DecisionPanel({
  decision,
  space,
  current,
  notCurrentText = copy.decision.notCurrent,
}: {
  /** The server's decision; undefined while there is none to show. */
  decision: Decision | undefined;
  space: SpaceView;
  current: boolean;
  /** Why it is not current, when not current (default: the feed is not live). */
  notCurrentText?: string;
}) {
  const { site = "" } = useParams();
  const related = [...new Set(decision?.reasons.flatMap((r) => r.related) ?? [])];
  const relatedPermits = related.filter((id) => id.startsWith(PERMIT_REF)).map((id) => id.slice(PERMIT_REF.length));
  const relatedOther = related.filter((id) => !id.startsWith(PERMIT_REF));
  const headingId = `decision-${space.id}`;

  return (
    <section className="decision" aria-labelledby={headingId}>
      <h2 id={headingId} className="decision__title">
        {space.name}
      </h2>
      {/* Only the verdict is announced when it changes, not every refetch. */}
      <p className="decision__verdict" aria-live="polite" aria-atomic="true">
        <Verdict value={decision?.verdict} current={current} size="large" />
      </p>
      {!current && decision !== undefined && (
        <p className="decision__stale small">{notCurrentText}</p>
      )}
      {decision !== undefined && (
        <>
          <h3>{copy.decision.reasons}</h3>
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
            <>
              <h3>{copy.decision.controls}</h3>
              <ul className="decision__controls">
                {decision.controls.map((c, i) => (
                  <li key={`${c.kind}-${i}`}>
                    <span className="mono">{c.kind}</span>
                    {Object.entries(c.params).map(([k, v]) => (
                      <span key={k} className="muted small">
                        {" "}
                        {k}: {v}
                      </span>
                    ))}
                  </li>
                ))}
              </ul>
            </>
          )}
          {relatedPermits.length > 0 && (
            <>
              <h3>{copy.decision.relatedPermits}</h3>
              <ul className="decision__related">
                {relatedPermits.map((id) => (
                  <li key={id}>
                    <Link className="mono" to={paths.permit(site, id)}>
                      {id}
                    </Link>
                  </li>
                ))}
              </ul>
            </>
          )}
          {relatedOther.length > 0 && (
            <>
              <h3>{copy.decision.related}</h3>
              <ul className="decision__related">
                {relatedOther.map((id) => (
                  <li key={id} className="mono">
                    {id}
                  </li>
                ))}
              </ul>
            </>
          )}
          <p className="muted small">{copy.decision.evaluatedAt(when(decision.evaluated_at))}</p>
        </>
      )}
    </section>
  );
}
