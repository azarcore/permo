// The phone's answer to "can I do this work here?": the room, one big word,
// one sentence, the first reason in plain words and the rest behind "Why".
// Display only: the verdict is the server's; when the answer may not be
// current the block is grey and says so (unknown is never green).

import { Link, useParams } from "react-router";

import type { Decision } from "../api/events";
import type { SpaceView } from "../api/queries";
import { paths } from "../app/paths";
import { copy, localName } from "../copy";
import { phraseReasons, type PhraseContext } from "../outcome/phrases";
import { whenShort } from "../permits/format";
import { shownVerdict, type VerdictShown } from "../verdict/Verdict";

const PERMIT_REF = "permit:";

function sentence(shown: VerdictShown, work: string): string {
  switch (shown) {
    case "green":
      return copy.phone.allowed(work);
    case "conditional":
      return copy.phone.allowedWithControls(work);
    case "red":
      return copy.phone.notAllowed(work);
    case "unknown":
      return copy.phone.notCurrent;
  }
}

export function PhoneVerdict({
  space,
  levelName,
  workTypeName,
  decision,
  current,
  greyReason,
  phrases,
  recordedAt,
}: {
  space: SpaceView;
  /** The level the room is on, when it is not the room itself. */
  levelName: string | null;
  workTypeName: string;
  decision: Decision;
  /** The answer may be shown in colour. */
  current: boolean;
  /** Why it is not current (shown in the grey block). */
  greyReason: string | null;
  phrases: PhraseContext;
  recordedAt: string;
}) {
  const { site = "" } = useParams();
  const shown = shownVerdict(decision.verdict, current);
  const lines = phraseReasons(decision.reasons, phrases);
  const first = lines[0];

  const permitIds: string[] = [];
  for (const l of lines) {
    for (const id of [l.permit, ...l.reasons.flatMap((r) => r.related.filter((x) => x.startsWith(PERMIT_REF)).map((x) => x.slice(PERMIT_REF.length)))]) {
      if (id !== undefined && !permitIds.includes(id)) permitIds.push(id);
    }
  }
  const headingId = `phone-${space.id}`;

  return (
    <section className="phone-answer" aria-labelledby={headingId}>
      <p className="phone-answer__where">
        {copy.phone.checking}
      </p>
      {levelName !== null && <p className="phone-answer__level muted small">{levelName}</p>}
      <h2 id={headingId} className="phone-answer__room">
        {space.name}
      </h2>
      {/* Only the verdict is announced when it changes, not every refetch. */}
      <div className={`phone-verdict phone-verdict--${shown}`} aria-live="polite" aria-atomic="true">
        <p className="phone-verdict__word">{copy.phone.word[shown]}</p>
        <p className="phone-verdict__what">{sentence(shown, workTypeName)}</p>
        {shown === "unknown" && greyReason !== null && (
          <p className="phone-verdict__why">{greyReason}</p>
        )}
      </div>
      {shown !== "unknown" && (
        <p className="phone-answer__first">{first === undefined ? copy.phone.noReasons : first.text}</p>
      )}
      {decision.controls.length > 0 && shown !== "unknown" && (
        <>
          <h3 className="phone-answer__h">{copy.phone.controls}</h3>
          <ul className="phone-answer__controls">
            {decision.controls.map((c, i) => (
              <li key={`${c.kind}-${i}`}>{c.kind.replace(/-/g, " ")}</li>
            ))}
          </ul>
        </>
      )}
      <details className="phone-answer__details">
        <summary>{copy.phone.why}</summary>
        {lines.length === 0 ? (
          <p className="muted">{copy.phone.noReasons}</p>
        ) : (
          <ul>
            {lines.map((l, i) => (
              <li key={`${l.text}-${i}`}>
                {!l.reasons.some((r) => r.message === l.text) && (
                  <p className="phone-answer__line">{l.text}</p>
                )}
                <ul>
                  {l.reasons.map((r, j) => (
                    <li key={`${r.code}-${j}`}>
                      <p>{r.message}</p>
                      <p className="muted small">
                        {copy.phone.source}: <span className="mono">{r.source}</span>
                      </p>
                    </li>
                  ))}
                </ul>
              </li>
            ))}
          </ul>
        )}
        {permitIds.length > 0 && (
          <>
            <h3 className="phone-answer__h">{copy.phone.permits}</h3>
            <ul className="phone-answer__permits">
              {permitIds.map((id) => {
                const p = phrases.permits.get(id);
                const work = p === undefined ? undefined : (phrases.workTypes.get(p.work_type) ?? localName(p.work_type));
                return (
                  <li key={id}>
                    <Link className="mono" to={paths.permit(site, id)}>
                      {id}
                    </Link>
                    {work !== undefined && <span> {work}</span>}
                  </li>
                );
              })}
            </ul>
          </>
        )}
      </details>
      <p className="muted small">{copy.answer.answeredBy(whenShort(recordedAt))}</p>
      <p className="muted small">{copy.check.recorded}</p>
    </section>
  );
}
