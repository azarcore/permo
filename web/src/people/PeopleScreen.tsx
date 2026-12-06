// People: everyone with a role at the site (or a training record there),
// their roles (a role whose courses are not all current can't be used:
// "Missing for gas tester" names the courses) and their training, newest
// first: current until a day, expires in some days, expired on a day, or
// withdrawn. Every member sees it; Record training and Withdraw training
// are shown to competency assessors and site admins, never for their own
// records (the server refuses self-recording). Record states are re-read
// against the client clock, so "current" never outlives its last day.

import { useMemo, useState } from "react";
import { useParams } from "react-router";

import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Card } from "@/components/ui/card";
import { cn } from "@/lib/utils";

import { useAuth } from "../api/auth";
import { userMessage } from "../api/client";
import { useMembers, usePeople, useSiteName, type PeopleView, type PersonView, type TrainingView } from "../api/queries";
import { isCompetencyAssessor, useSite } from "../api/sites";
import { ErrorNotice } from "../app/Notice";
import { PageHeader } from "../app/PageHeader";
import { IdPill, SOFT_CARD } from "../app/soft";
import { useNow } from "../app/useNow";
import { copy, roleLabel } from "../copy";
import { SECTION_TITLE } from "../permits/section";
import { ActorName, actorLabel } from "./ActorName";
import {
  courseName,
  dateLong,
  personLapsedSinceFetch,
  roleUsableNow,
  stateAt,
  stateWords,
  useRecheckAtLapse,
} from "./model";
import { TrainingForm } from "./TrainingForm";
import { WithdrawTraining, type WithdrawTarget } from "./WithdrawTraining";

export function PeopleScreen() {
  const { site = "" } = useParams();
  const { actor: me } = useAuth();
  const siteName = useSiteName(site);
  const siteQuery = useSite(site);
  const people = usePeople(site);
  const members = useMembers(site);
  const assessor = isCompetencyAssessor(siteQuery.data?.roles_of_caller);
  const [withdrawing, setWithdrawing] = useState<WithdrawTarget | null>(null);
  const now = useNow();

  const view = people.data;
  useRecheckAtLapse(site, view);
  const personName = useMemo(() => {
    const byActor = new Map((view?.people ?? []).map((x) => [x.actor, x.name]));
    return (actor: string) => {
      const name = byActor.get(actor);
      return name != null && name !== "" ? name : actorLabel(members.data, actor);
    };
  }, [view, members.data]);

  return (
    <section className="grid gap-6" aria-labelledby="people-title">
      <PageHeader help="people" titleId="people-title" eyebrow={siteName} title={copy.people.title} subtitle={copy.people.intro} />
      {people.isPending && <p className="text-sm text-muted-foreground">{copy.people.loading}</p>}
      {/* Old data after a failed refetch: kept, with the failure shown. */}
      {people.isError && (
        <ErrorNotice
          message={`${copy.people.loadFailed} ${userMessage(people.error)}`}
          onRetry={() => void people.refetch()}
        />
      )}

      {view !== undefined && (
        <div className="grid items-start gap-4 md:gap-6 xl:grid-cols-[minmax(0,3fr)_minmax(0,2fr)]">
          <section className="grid min-w-0 gap-3" aria-labelledby="people-list">
            <h2 id="people-list" className={SECTION_TITLE}>
              {copy.people.title}
            </h2>
            {view.people.length === 0 ? (
              <Card className={cn(SOFT_CARD, "py-0")}>
                <p className="px-5 py-8 text-center text-sm text-muted-foreground">{copy.people.none}</p>
              </Card>
            ) : (
              <ul className="grid gap-3">
                {view.people.map((person) => (
                  <li key={person.actor}>
                    <PersonCard
                      person={person}
                      view={view}
                      name={personName(person.actor)}
                      isMe={person.actor === me}
                      now={now}
                      onWithdraw={
                        assessor && person.actor !== me
                          ? (record) =>
                              setWithdrawing({
                                record: record.id,
                                course: courseName(view.courses, record.course),
                                person: personName(person.actor),
                              })
                          : undefined
                      }
                    />
                  </li>
                ))}
              </ul>
            )}
          </section>

          {assessor && (
            <div className="grid min-w-0 gap-4 md:gap-6">
              {/* Both stay mounted while the screen is: a refetch must not close an open signing. */}
              <WithdrawTraining site={site} target={withdrawing} onClose={() => setWithdrawing(null)} />
              <TrainingForm site={site} view={view} me={me} personName={personName} />
            </div>
          )}
        </div>
      )}
    </section>
  );
}

function PersonCard({
  person,
  view,
  name,
  isMe,
  now,
  onWithdraw,
}: {
  person: PersonView;
  view: PeopleView;
  name: string;
  isMe: boolean;
  /** The client clock (ms) record states are read against. */
  now: number;
  /** Absent: no Withdraw training buttons (not an assessor, or their own records). */
  onWithdraw?: (record: TrainingView) => void;
}) {
  const p = copy.people;
  const headingId = `person-${person.actor}`;
  const unusable = person.roles.filter((r) => !r.usable);
  // A record ran out since the server answered: no role of theirs is shown
  // usable until it answers again (the recheck is scheduled for that moment).
  const lapsed = personLapsedSinceFetch(person, now);
  // Newest first (the server lists them in record order).
  const records = [...person.training].reverse();
  return (
    <Card role="region" aria-labelledby={headingId} className={cn(SOFT_CARD, "gap-3 p-5")}>
      <h3 id={headingId} className="text-base leading-tight font-extrabold tracking-[-0.02em]">
        {name}
        {isMe && <span className="ml-1.5 font-semibold text-muted-foreground">{p.you}</span>}
      </h3>
      <div className="grid gap-1.5">
        <p className="text-xs font-bold tracking-[0.06em] text-muted-foreground uppercase">{p.roles}</p>
        {person.roles.length === 0 ? (
          <p className="text-sm text-muted-foreground">{p.noRoles}</p>
        ) : (
          <ul className="flex flex-wrap gap-2">
            {person.roles.map((r) => {
              const usable = roleUsableNow(person, r, now);
              return (
                <li key={r.role}>
                  <Badge variant={usable ? "secondary" : "outline"} className={cn(!usable && "font-bold")}>
                    {usable ? roleLabel(r.role) : r.usable ? p.roleRechecking(r.role) : p.roleNotUsable(r.role)}
                  </Badge>
                </li>
              );
            })}
          </ul>
        )}
        {lapsed && <p className="border-l-4 border-foreground pl-2 text-sm font-semibold">{p.rechecking}</p>}
        {unusable.map((r) => (
          // A role that can't be used: ink bar and weight, never a verdict colour.
          <p key={r.role} className="border-l-4 border-foreground pl-2 text-sm font-semibold">
            {p.missingFor(r.role)}: {r.missing.map((c) => courseName(view.courses, c)).join(", ")}
          </p>
        ))}
      </div>
      <div className="grid gap-1.5">
        <p className="text-xs font-bold tracking-[0.06em] text-muted-foreground uppercase">{p.training}</p>
        {records.length === 0 ? (
          <p className="text-sm text-muted-foreground">{p.noTraining}</p>
        ) : (
          <ul className="grid gap-2">
            {records.map((r) => (
              <TrainingRow key={r.id} record={r} view={view} now={now} onWithdraw={onWithdraw} />
            ))}
          </ul>
        )}
      </div>
    </Card>
  );
}

function TrainingRow({
  record: r,
  view,
  now,
  onWithdraw,
}: {
  record: TrainingView;
  view: PeopleView;
  now: number;
  onWithdraw?: (record: TrainingView) => void;
}) {
  const p = copy.people;
  const state = stateAt(r, now);
  const lapsed = state === "expired" || state === "withdrawn";
  return (
    <li className="grid gap-1 rounded-xl bg-tile px-3.5 py-2.5 text-sm">
      <p className="flex flex-wrap items-center gap-2 font-bold">
        <IdPill id={r.id} /> {courseName(view.courses, r.course)}
      </p>
      <p
        className={cn(
          lapsed && "border-l-4 border-foreground pl-2 font-extrabold",
          state === "expiring" && "font-semibold",
        )}
      >
        {stateWords(r, now)}
      </p>
      {r.withdrawn != null && r.withdrawn.reason != null && r.withdrawn.reason !== "" && (
        <p>{p.withdrawnReason(r.withdrawn.reason)}</p>
      )}
      <p className="text-xs text-muted-foreground">
        {p.passedOn(dateLong(r.passed_on))}
        {r.certificate != null && r.certificate !== "" && <> · {p.certificate(r.certificate)}</>}
        {" · "}
        {p.recordedBy} <ActorName id={r.recorded_by} />
        {r.withdrawn != null && (
          <>
            {" · "}
            {p.withdrawnBy} <ActorName id={r.withdrawn.by} />
          </>
        )}
      </p>
      {onWithdraw !== undefined && state !== "withdrawn" && (
        <Button type="button" variant="outline" size="sm" className="w-fit" onClick={() => onWithdraw(r)}>
          {p.withdraw}
          <span className="sr-only">
            {" "}
            {r.id}
          </span>
        </Button>
      )}
    </li>
  );
}
