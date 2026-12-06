// A recorded event's outcome: success, or the server's refusal in plain
// words (with the recorded decision's verdict when the safety check
// blocked it). Nothing here is decided by the UI.

import { useEffect, useId, useRef } from "react";
import { useParams } from "react-router";

import { cn } from "@/lib/utils";

import { useAuth } from "../api/auth";
import type { EventBody, Outcome as OutcomeValue, TrainingRefusal } from "../api/events";
import { usePeople } from "../api/queries";
import { useNow } from "../app/useNow";
import { copy } from "../copy";
import { WhyLink } from "../help/WhyLink";
import { refusalLines } from "../people/model";
import { Verdict } from "../verdict/Verdict";
import { explain, type ExplainContext } from "./explain";

/** The event's outcome; an event without one (a recorded check) succeeded. */
export function outcomeOf(event: EventBody): OutcomeValue {
  return "outcome" in event ? event.outcome : { result: "ok" };
}

export function isRefusal(event: EventBody): boolean {
  return outcomeOf(event).result !== "ok" && outcomeOf(event).result !== "state";
}

const TRAINING_ERRORS = new Set(["TrainingNotCurrent", "HolderTrainingNotCurrent"]);

export function Outcome({
  event,
  context,
  refusal,
  autoFocus = false,
}: {
  event: EventBody;
  /** Facts the event does not carry (needed roles, the permit's state). */
  context?: ExplainContext;
  /** A training refusal's details (the 201 body's `refusal`): the courses not current. */
  refusal?: TrainingRefusal | null;
  /** Move focus to the title when shown (e.g. a dialog's last step). */
  autoFocus?: boolean;
}) {
  const { site = "" } = useParams();
  const titleId = useId();
  const titleRef = useRef<HTMLHeadingElement>(null);
  const outcome = outcomeOf(event);
  const decision = context?.decision ?? ("decision" in event ? event.decision : null);
  const transition = event.kind === "permit_transitioned" ? event.transition.name : undefined;
  const { title, details, helpKey } = explain(outcome, { transition, ...context, decision });
  const refused = isRefusal(event);
  const showTraining = refusal != null && outcome.result === "error" && TRAINING_ERRORS.has(outcome.error);
  const trainingLines = useTrainingLines(site, showTraining ? refusal : null);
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
      {trainingLines.length > 0 && (
        <ul className="grid gap-1 pl-1 text-sm font-semibold">
          {trainingLines.map((line) => (
            <li key={line}>{line}</li>
          ))}
        </ul>
      )}
      {details.length > 0 && (
        <ul className="grid list-disc gap-1 pl-5 text-sm">
          {details.map((d, i) => (
            <li key={i}>{d}</li>
          ))}
        </ul>
      )}
      {refused && (
        <div className="flex flex-wrap items-center justify-between gap-x-3">
          <p className="text-xs text-muted-foreground">{copy.outcome.recorded}</p>
          {helpKey !== undefined && site !== "" && (
            // The case facts are the lines shown above, as shown.
            <WhyLink site={site} helpKey={helpKey} facts={[...trainingLines, ...details]} />
          )}
        </div>
      )}
    </section>
  );
}

/**
 * Each course of a training refusal in plain words ("Your gas testing
 * training expired on 3 March 2026"), read from the people view; the
 * course names alone while it loads or when it could not be read. None
 * without a refusal to show.
 */
function useTrainingLines(site: string, refusal: TrainingRefusal | null): string[] {
  const { actor } = useAuth();
  const people = usePeople(site, { enabled: site !== "" && refusal !== null });
  const now = useNow();
  return refusal === null ? [] : refusalLines(refusal, people.data, actor, now);
}
