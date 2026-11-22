// A recorded event's outcome: success, or the server's refusal in plain
// words (with the recorded decision's verdict when the safety check
// blocked it). Nothing here is decided by the UI.

import { useEffect, useId, useRef } from "react";

import type { EventBody, Outcome as OutcomeValue } from "../api/events";
import { copy } from "../copy";
import { Verdict } from "../verdict/Verdict";
import { explain, type ExplainContext } from "./explain";

/** The event's outcome; an event without one (a recorded check) succeeded. */
export function outcomeOf(event: EventBody): OutcomeValue {
  return "outcome" in event ? event.outcome : { result: "ok" };
}

export function isRefusal(event: EventBody): boolean {
  return outcomeOf(event).result !== "ok" && outcomeOf(event).result !== "state";
}

export function Outcome({
  event,
  context,
  autoFocus = false,
}: {
  event: EventBody;
  /** Facts the event does not carry (needed roles, the permit's state). */
  context?: ExplainContext;
  /** Move focus to the title when shown (e.g. a dialog's last step). */
  autoFocus?: boolean;
}) {
  const titleId = useId();
  const titleRef = useRef<HTMLHeadingElement>(null);
  const outcome = outcomeOf(event);
  const decision = context?.decision ?? ("decision" in event ? event.decision : null);
  const transition = event.kind === "permit_transitioned" ? event.transition.name : undefined;
  const { title, details } = explain(outcome, { transition, ...context, decision });
  const refused = isRefusal(event);
  const showVerdict =
    refused &&
    decision !== null &&
    outcome.result === "error" &&
    (outcome.error === "Blocked" || outcome.error === "ControlsNotConfirmed");

  useEffect(() => {
    if (autoFocus) titleRef.current?.focus();
  }, [autoFocus]);

  return (
    <section className={`outcome outcome--${refused ? "refused" : "done"}`} aria-labelledby={titleId}>
      <h3 id={titleId} ref={titleRef} tabIndex={-1} className="outcome__title">
        <span aria-hidden="true" className="outcome__icon">
          {refused ? "!" : "✓"}
        </span>
        {title}
      </h3>
      {showVerdict && <Verdict value={decision.verdict} current />}
      {details.length > 0 && (
        <ul className="outcome__details">
          {details.map((d, i) => (
            <li key={i}>{d}</li>
          ))}
        </ul>
      )}
      {refused && <p className="muted small">{copy.outcome.recorded}</p>}
    </section>
  );
}
