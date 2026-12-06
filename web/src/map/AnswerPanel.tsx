// The answer for one room, in plain words: the verdict, why (the server's
// reasons rephrased, each with the server's own message one click away), the
// permits involved, and the controls needed. Display only: nothing here
// decides or infers anything.

import { ChevronDownIcon } from "lucide-react";
import { useState, type ReactNode } from "react";
import { Link, useParams } from "react-router";

import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Card } from "@/components/ui/card";
import { Collapsible, CollapsibleContent, CollapsibleTrigger } from "@/components/ui/collapsible";
import { cn } from "@/lib/utils";

import type { Decision } from "../api/events";
import { useMembers, type SpaceView } from "../api/queries";
import { paths } from "../app/paths";
import { IdPill, SOFT_CARD } from "../app/soft";
import { copy, localName } from "../copy";
import { DEMO } from "../demo/mode";
import { WhyLink } from "../help/WhyLink";
import { actorLabel } from "../people/ActorName";
import { lineFacts, phraseReasons, type PhraseContext } from "../outcome/phrases";
import { whenShort } from "../permits/format";
import { shownVerdict, type VerdictShown } from "../verdict/Verdict";

const PERMIT_REF = "permit:";

export const VERDICT_GLYPH: Record<VerdictShown, string> = { green: "✓", conditional: "!", red: "✕", unknown: "?" };

/** The verdict line: the verdict's tint with a bar in its colour. */
export const VERDICT_LINE: Record<VerdictShown, string> = {
  green: "border-verdict-ok bg-verdict-ok-bg",
  conditional: "border-verdict-ctl bg-verdict-ctl-bg",
  red: "border-verdict-no bg-verdict-no-bg",
  // Not current: ink on grey, dotted, never white on grey.
  unknown: "border-dotted border-verdict-unk bg-verdict-unk-bg outline-2 -outline-offset-2 outline-verdict-unk outline-dotted",
};

export const VERDICT_ICON: Record<VerdictShown, string> = {
  green: "bg-verdict-ok text-white",
  conditional: "bg-verdict-ctl text-white",
  red: "bg-verdict-no text-white",
  unknown: "border-2 border-foreground bg-verdict-unk-bg text-foreground",
};

/**
 * A closed-by-default disclosure. Its content stays in the page while closed
 * (hidden), as a <details> would: the server's words are one click away.
 */
function Disclosure({
  label,
  className,
  children,
}: {
  label: string;
  className?: string;
  children: ReactNode;
}) {
  const [open, setOpen] = useState(false);
  return (
    <Collapsible open={open} onOpenChange={setOpen} className={className}>
      <CollapsibleTrigger asChild>
        <Button variant="ghost" size="sm" className="-ml-2 h-8 gap-1 px-2 text-primary hover:text-primary">
          {label}
          <ChevronDownIcon aria-hidden="true" className={cn("transition-transform", open && "rotate-180")} />
        </Button>
      </CollapsibleTrigger>
      <CollapsibleContent forceMount hidden={!open}>
        {children}
      </CollapsibleContent>
    </Collapsible>
  );
}

export function AnswerPanel({
  decision,
  space,
  levelName,
  current,
  picked,
  phrases,
  notCurrentText = copy.decision.notCurrent,
  className,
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
  className?: string;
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
      <Disclosure label={copy.answer.lastKnown} className="answer__last grid gap-4">
        <div className="grid gap-4 pt-2">{body}</div>
      </Disclosure>
    );

  const headingId = `answer-${space.id}`;
  const heading = "text-xs font-bold tracking-[0.08em] text-muted-foreground uppercase";
  return (
    <Card className={cn(SOFT_CARD, "gap-0 py-0", className)}>
      <section className="answer grid gap-4 p-5" aria-labelledby={headingId}>
        <div className="grid gap-0.5">
          {levelName !== null && <p className="text-xs font-semibold text-muted-foreground">{levelName}</p>}
          <h2 id={headingId} className="text-xl leading-snug font-extrabold tracking-[-0.02em]">
            {space.name}
          </h2>
        </div>
        {/* Only the verdict is announced when it changes, not every refetch.
            answer__verdict--<shown> is a test hook. */}
        <p
          className={cn(
            `answer__verdict answer__verdict--${shown}`,
            "m-0 flex items-center gap-3 rounded-xl border-0 border-l-[6px] px-4 py-3.5 text-xl leading-tight font-extrabold tracking-[-0.01em] text-foreground",
            VERDICT_LINE[shown],
          )}
          aria-live="polite"
          aria-atomic="true"
        >
          <span
            className={cn(
              "answer__icon grid size-8 shrink-0 place-items-center rounded-full text-base leading-none font-bold",
              VERDICT_ICON[shown],
            )}
            aria-hidden="true"
          >
            {VERDICT_GLYPH[shown]}
          </span>
          <span>{word}</span>
        </p>
        {!current && decision !== undefined && <p className="text-sm font-semibold">{notCurrentText}</p>}
        {/* Not current: only the grey verdict and the note show; what the
            server last said is kept, closed, behind a disclosure. */}
        {decision !== undefined &&
          wrap(
            <>
              {lines.length === 0 ? (
                <p className="text-sm text-muted-foreground">{copy.answer.noReasons}</p>
              ) : (
                <ul className="answer__reasons grid gap-3">
                  {lines.map((l, i) => (
                    <li key={`${l.text}-${i}`} className="grid gap-0.5">
                      <div className="flex items-start justify-between gap-2">
                        <p className="text-sm font-medium">
                          {l.text}
                          {l.reasons.length > 1 && (
                            <span className="font-normal text-muted-foreground">
                              {" "}
                              {copy.answer.reasonCount(l.reasons.length)}
                            </span>
                          )}
                        </p>
                        <WhyLink site={site} helpKey={l.helpKey} facts={lineFacts(l)} className="-mt-2.5 md:-mt-1.5" />
                      </div>
                      <Disclosure label={copy.answer.details}>
                        <ul className="mt-1 grid gap-2 border-l-2 border-hairline pl-3">
                          {l.reasons.map((r, j) => (
                            <li key={`${r.code}-${j}`} className="grid gap-0.5 text-sm">
                              <p>{r.message}</p>
                              <p className="text-xs text-muted-foreground">
                                {copy.answer.source}: <span className="font-mono">{r.source}</span>
                              </p>
                            </li>
                          ))}
                        </ul>
                      </Disclosure>
                    </li>
                  ))}
                </ul>
              )}
              {permitIds.length > 0 && (
                <div className="grid gap-2">
                  <h3 className={heading}>{copy.answer.relatedPermits}</h3>
                  <ul className="grid gap-2">
                    {permitIds.map((id) => {
                      const p = phrases.permits.get(id);
                      const work =
                        p === undefined ? undefined : (phrases.workTypes.get(p.work_type) ?? localName(p.work_type));
                      return (
                        <li key={id} className="grid gap-1.5 rounded-2xl bg-tile p-3.5">
                          <Link
                            className="flex items-center gap-2 rounded-xl text-sm font-bold underline-offset-4 outline-none hover:text-primary hover:underline focus-visible:ring-[3px] focus-visible:ring-ring"
                            to={paths.permit(site, id)}
                          >
                            <IdPill id={id} />
                            {work !== undefined && <span> {work}</span>}
                          </Link>
                          {p !== undefined && (
                            <p className="text-xs text-muted-foreground">
                              {!members.isPending && `${actorLabel(members.data, p.holder)} ${copy.answer.holds}`}
                              {p.window.end != null && ` ${copy.answer.plannedEnd(whenShort(p.window.end))}`}
                            </p>
                          )}
                        </li>
                      );
                    })}
                  </ul>
                </div>
              )}
              {decision.controls.length > 0 && (
                <div className="grid gap-2">
                  <h3 className={heading}>{copy.answer.controls}</h3>
                  <ul className="flex flex-wrap gap-1.5">
                    {decision.controls.map((c, i) => (
                      <li key={`${c.kind}-${i}`}>
                        <Badge variant="outline">{c.kind.replace(/-/g, " ")}</Badge>
                      </li>
                    ))}
                  </ul>
                </div>
              )}
              <p className="text-xs text-muted-foreground">{(DEMO ? copy.demo.answeredAt : copy.answer.answeredBy)(whenShort(decision.evaluated_at))}</p>
            </>,
          )}
      </section>
    </Card>
  );
}
