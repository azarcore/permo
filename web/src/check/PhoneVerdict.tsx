// The phone's answer to "can I do this work here?": the room, one big word,
// one sentence, the first reason in plain words and the rest behind "Why".
// Display only: the verdict is the server's; when the answer may not be
// current the block is grey and says so (unknown is never green).

import { ChevronRightIcon } from "lucide-react";
import { Link, useParams } from "react-router";

import { Badge } from "@/components/ui/badge";
import { cn } from "@/lib/utils";

import type { Decision } from "../api/events";
import type { SpaceView } from "../api/queries";
import { paths } from "../app/paths";
import { ID_PILL } from "../app/soft";
import { copy, localName } from "../copy";
import { DEMO } from "../demo/mode";
import { WhyLink } from "../help/WhyLink";
import { lineFacts, phraseReasons, type PhraseContext } from "../outcome/phrases";
import { whenShort } from "../permits/format";
import { shownVerdict, type VerdictShown } from "../verdict/Verdict";

const PERMIT_REF = "permit:";

/**
 * The full-width verdict block: white on the verdict colour; not current is
 * ink on grey with a dotted outline (never white on grey, never green).
 */
const BLOCK_CLASSES: Record<VerdictShown, string> = {
  green: "bg-verdict-ok text-white",
  conditional: "bg-verdict-ctl text-white",
  red: "bg-verdict-no text-white",
  unknown: "bg-verdict-unk-bg text-foreground outline-2 -outline-offset-2 outline-verdict-unk outline-dotted",
};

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

  // phone-answer, phone-verdict, phone-verdict--<shown>, phone-verdict__word
  // and phone-answer__details stay as hooks (unit and e2e tests).
  return (
    // A section (the e2e finds section.phone-answer) with the Card's look.
    <section
      className="phone-answer flex flex-col rounded-2xl border border-hairline bg-card px-5 py-5 text-card-foreground"
      aria-labelledby={headingId}
    >
      <p className="text-sm font-semibold text-muted-foreground">{copy.phone.checking}</p>
      {levelName !== null && <p className="text-xs text-muted-foreground">{levelName}</p>}
      <h2 id={headingId} className="text-2xl leading-tight font-extrabold tracking-[-0.02em] [overflow-wrap:anywhere]">
        {space.name}
      </h2>
      {/* Only the verdict is announced when it changes, not every refetch. */}
      <div
        className={cn(
          `phone-verdict phone-verdict--${shown}`,
          "mt-4 mb-2 grid gap-2 rounded-2xl px-4 py-6 [overflow-wrap:anywhere]",
          BLOCK_CLASSES[shown],
        )}
        aria-live="polite"
        aria-atomic="true"
      >
        <p className="phone-verdict__word text-[56px] leading-none font-extrabold tracking-[-0.02em]">
          {copy.phone.word[shown]}
        </p>
        <p className="text-lg">{sentence(shown, workTypeName)}</p>
        {shown === "unknown" && greyReason !== null && <p className="font-semibold">{greyReason}</p>}
      </div>
      {shown !== "unknown" && (
        // The Why? sits beside the reason, below the verdict block: never on it.
        <div className="my-3 flex items-start justify-between gap-2">
          <p className="text-[1.0625rem]">{first === undefined ? copy.phone.noReasons : first.text}</p>
          {first !== undefined && (
            <WhyLink site={site} helpKey={first.helpKey} facts={lineFacts(first)} className="-mt-2" />
          )}
        </div>
      )}
      {decision.controls.length > 0 && shown !== "unknown" && (
        <>
          <h3 className="mt-3 mb-1 text-[0.9375rem] font-extrabold">{copy.phone.controls}</h3>
          <ul className="list-disc pl-5">
            {decision.controls.map((c, i) => (
              <li key={`${c.kind}-${i}`}>{c.kind.replace(/-/g, " ")}</li>
            ))}
          </ul>
        </>
      )}
      <details className="phone-answer__details group my-3 border-t border-hairline pt-1">
        <summary className="flex min-h-11 cursor-pointer list-none items-center gap-1.5 font-semibold text-primary [&::-webkit-details-marker]:hidden">
          <ChevronRightIcon aria-hidden="true" className="size-4 transition-transform group-open:rotate-90" />
          {copy.phone.why}
        </summary>
        {lines.length === 0 ? (
          <p className="text-sm text-muted-foreground">{copy.phone.noReasons}</p>
        ) : (
          <ul className="grid gap-3">
            {lines.map((l, i) => (
              <li key={`${l.text}-${i}`}>
                <div className="flex items-start justify-between gap-2">
                  {!l.reasons.some((r) => r.message === l.text) && <p className="font-semibold">{l.text}</p>}
                  <WhyLink site={site} helpKey={l.helpKey} facts={lineFacts(l)} className="-mt-2 ml-auto" />
                </div>
                <ul className="mt-1 grid gap-2 border-l-2 border-hairline pl-3">
                  {l.reasons.map((r, j) => (
                    <li key={`${r.code}-${j}`}>
                      <p className="text-sm">{r.message}</p>
                      <p className="text-xs text-muted-foreground">
                        {copy.phone.source}: <span className="font-mono">{r.source}</span>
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
            <h3 className="mt-4 mb-1 text-[0.9375rem] font-extrabold">{copy.phone.permits}</h3>
            <ul className="grid">
              {permitIds.map((id) => {
                const p = phrases.permits.get(id);
                const work = p === undefined ? undefined : (phrases.workTypes.get(p.work_type) ?? localName(p.work_type));
                return (
                  // A permit link is a control: at least 44 px tall.
                  <li key={id} className="flex min-h-11 items-center gap-2">
                    <Badge asChild variant="outline" className={cn(ID_PILL, "h-11 min-w-11 justify-center rounded-xl px-3")}>
                      <Link to={paths.permit(site, id)}>{id}</Link>
                    </Badge>
                    {work !== undefined && <span className="text-sm">{work}</span>}
                  </li>
                );
              })}
            </ul>
          </>
        )}
      </details>
      <p className="text-xs text-muted-foreground">{(DEMO ? copy.demo.answeredAt : copy.answer.answeredBy)(whenShort(recordedAt))}</p>
      <p className="text-xs text-muted-foreground">{DEMO ? copy.check.recordedDemo : copy.check.recorded}</p>
    </section>
  );
}
