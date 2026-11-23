// A recorded event's outcome: success, or the server's refusal in plain
// words (with the recorded decision's verdict when the safety check
// blocked it). Nothing here is decided by the UI.

import { useEffect, useId, useRef } from "react";

import { cn } from "@/lib/utils";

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

  // outcome / outcome--done / outcome--refused stay as hooks. A refusal is
  // the server's word in ink with a bar, never a safety colour (a blocked
  // check shows its verdict badge, which carries the colour).
  return (
    <section
      className={cn(
        `outcome outcome--${refused ? "refused" : "done"}`,
        "grid gap-2 rounded-2xl border border-hairline bg-card px-4 py-3.5",
        refused && "border-l-4 border-l-foreground",
      )}
      aria-labelledby={titleId}
    >
      <h3
        id={titleId}
        ref={titleRef}
        tabIndex={-1}
        className="flex items-start gap-2 text-base leading-snug font-extrabold tracking-[-0.01em] outline-none"
      >
        <span
          aria-hidden="true"
          className={cn(
            "mt-px grid size-5 shrink-0 place-items-center rounded-full text-xs font-bold",
            refused ? "bg-foreground text-background" : "border-[1.5px] border-foreground text-foreground",
          )}
        >
          {refused ? "!" : "✓"}
        </span>
        {title}
      </h3>
      {showVerdict && (
        <div>
          <Verdict value={decision.verdict} current />
        </div>
      )}
      {details.length > 0 && (
        <ul className="grid list-disc gap-1 pl-5 text-sm">
          {details.map((d, i) => (
            <li key={i}>{d}</li>
          ))}
        </ul>
      )}
      {refused && <p className="text-xs text-muted-foreground">{copy.outcome.recorded}</p>}
    </section>
  );
}
