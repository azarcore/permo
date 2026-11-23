// The answer for one room, in plain words: the verdict, why (the server's
// reasons rephrased, each with the server's own message one click away), the
// permits involved, and the controls needed. Display only: nothing here
// decides or infers anything.

import type { ReactNode } from "react";
import { Link, useParams } from "react-router";

import type { Decision } from "../api/events";
import { useMembers, type SpaceView } from "../api/queries";
import { paths } from "../app/paths";
import { copy, localName } from "../copy";
import { actorLabel } from "../people/ActorName";
import { phraseReasons, type PhraseContext } from "../outcome/phrases";
import { whenShort } from "../permits/format";
import { shownVerdict, type VerdictShown } from "../verdict/Verdict";

const PERMIT_REF = "permit:";

const ICONS: Record<VerdictShown, string> = { green: "✓", conditional: "!", red: "✕", unknown: "?" };

export function AnswerPanel({
  decision,
  space,
  levelName,
  current,
  picked,
  phrases,
  notCurrentText = copy.decision.notCurrent,
}: {
  decision: Decision | undefined;
  space: SpaceView;
  /** Shown above the room name. */
  levelName: string | null;
  current: boolean;
  /** A time was picked (changes the red wording). */
  picked: boolean;
  phrases: PhraseContext;
  notCurrentText?: string;
}) {
  const { site = "" } = useParams();
  const members = useMembers(site);
  const shown = shownVerdict(decision?.verdict, current);
  const a = copy.answer.verdict;
  const word = shown === "red" && picked ? a.redPicked : a[shown];
  const lines = phraseReasons(decision?.reasons ?? [], phrases);

  const permitIds: string[] = [];
  const addPermit = (id: string) => {
    if (!permitIds.includes(id)) permitIds.push(id);
  };
  for (const l of lines) {
    if (l.permit !== undefined) addPermit(l.permit);
    for (const r of l.reasons) {
      for (const rel of r.related) if (rel.startsWith(PERMIT_REF)) addPermit(rel.slice(PERMIT_REF.length));
    }
  }

  const wrap = (body: ReactNode) =>
    current ? (
      body
    ) : (
      <details className="answer__last">
        <summary>{copy.answer.lastKnown}</summary>
        {body}
      </details>
    );

  const headingId = `answer-${space.id}`;
  return (
    <section className="answer" aria-labelledby={headingId}>
      {levelName !== null && <p className="answer__level">{levelName}</p>}
      <h2 id={headingId} className="answer__title">
        {space.name}
      </h2>
      {/* Only the verdict is announced when it changes, not every refetch. */}
      <p className={`answer__verdict answer__verdict--${shown}`} aria-live="polite" aria-atomic="true">
        <span className="answer__icon" aria-hidden="true">
          {ICONS[shown]}
        </span>
        <span className="answer__word">{word}</span>
      </p>
      {!current && decision !== undefined && <p className="answer__stale small">{notCurrentText}</p>}
      {/* Not current: only the grey verdict and the note show; what the
          server last said is kept, closed, behind a disclosure. */}
      {decision !== undefined &&
        wrap(
          <>
          {lines.length === 0 ? (
            <p className="muted">{copy.answer.noReasons}</p>
          ) : (
            <ul className="answer__reasons">
              {lines.map((l, i) => (
                <li key={`${l.text}-${i}`}>
                  <p className="answer__line">
                    {l.text}
                    {l.reasons.length > 1 && (
                      <span className="answer__count muted small"> {copy.answer.reasonCount(l.reasons.length)}</span>
                    )}
                  </p>
                  <details className="answer__details">
                    <summary>{copy.answer.details}</summary>
                    <ul>
                      {l.reasons.map((r, j) => (
                        <li key={`${r.code}-${j}`}>
                          <p>{r.message}</p>
                          <p className="muted small">
                            {copy.answer.source}: <span className="mono">{r.source}</span>
                          </p>
                        </li>
                      ))}
                    </ul>
                  </details>
                </li>
              ))}
            </ul>
          )}
          {permitIds.length > 0 && (
            <>
              <h3>{copy.answer.relatedPermits}</h3>
              <ul className="answer__permits">
                {permitIds.map((id) => {
                  const p = phrases.permits.get(id);
                  const work = p === undefined ? undefined : (phrases.workTypes.get(p.work_type) ?? localName(p.work_type));
                  return (
                    <li key={id}>
                      <Link className="answer__permit" to={paths.permit(site, id)}>
                        <span className="mono">{id}</span>
                        {work !== undefined && <span> {work}</span>}
                      </Link>
                      {p !== undefined && (
                        <p className="small">
                          {!members.isPending && `${actorLabel(members.data, p.holder)} ${copy.answer.holds}`}
                          {p.window.end != null && ` ${copy.answer.plannedEnd(whenShort(p.window.end))}`}
                        </p>
                      )}
                    </li>
                  );
                })}
              </ul>
            </>
          )}
          {decision.controls.length > 0 && (
            <>
              <h3>{copy.answer.controls}</h3>
              <ul className="answer__controls">
                {decision.controls.map((c, i) => (
                  <li key={`${c.kind}-${i}`}>{c.kind.replace(/-/g, " ")}</li>
                ))}
              </ul>
            </>
          )}
          <p className="muted small">{copy.answer.answeredBy(whenShort(decision.evaluated_at))}</p>
        </>,
        )}
    </section>
  );
}
