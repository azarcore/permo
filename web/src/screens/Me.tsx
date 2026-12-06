// "Me": who is signed in, on which site, with which roles, and their own
// training (what expires soon, what has run out, what a role they hold is
// missing). The phone's stand-in for the desktop account menu.

import { Link, useParams } from "react-router";

import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Card, CardContent } from "@/components/ui/card";
import { cn } from "@/lib/utils";

import { useAuth } from "../api/auth";
import { userMessage } from "../api/client";
import { useMembers, usePeople, type PeopleView } from "../api/queries";
import { hasSiteRole, isSafetyManager, useSite, useSites } from "../api/sites";
import { ErrorNotice } from "../app/Notice";
import { PageHeader } from "../app/PageHeader";
import { paths } from "../app/paths";
import { SOFT_CARD } from "../app/soft";
import { useNow } from "../app/useNow";
import { actorLabel } from "../people/ActorName";
import { copy, roleLabel } from "../copy";
import {
  courseName,
  courseStanding,
  coursesOf,
  lapsedSinceFetch,
  rolesMissing,
  stateWords,
  useRecheckAtLapse,
} from "../people/model";

export function Me() {
  const { site = "" } = useParams();
  const { actor, signOut } = useAuth();
  const members = useMembers(site);
  const siteQuery = useSite(site);
  const sites = useSites();
  // The name, never the id; nothing while the member list loads.
  const shownName = actor === null || members.isPending ? "" : actorLabel(members.data, actor);
  const roles = siteQuery.data?.roles_of_caller ?? [];
  const people = usePeople(site, { enabled: hasSiteRole(roles) });
  useRecheckAtLapse(site, people.data);

  // At least 48 px tall: every phone control is a 44 px target or more.
  const action = "h-12 w-full font-bold";

  return (
    <section className="mx-auto grid max-w-md gap-4" aria-labelledby="me-title">
      <PageHeader help="me" titleId="me-title" title={copy.me.title} />
      <Card className={SOFT_CARD}>
        <CardContent>
          {/* me__name / me__site are test hooks, not styles. */}
          <dl className="grid gap-5">
            <div className="grid gap-1">
              <dt className="text-sm font-semibold text-muted-foreground">{copy.me.name}</dt>
              <dd className="me__name text-lg font-extrabold tracking-[-0.01em] break-words">{shownName}</dd>
            </div>
            <div className="grid gap-1">
              <dt className="text-sm font-semibold text-muted-foreground">{copy.me.site}</dt>
              <dd className="me__site text-lg font-extrabold tracking-[-0.01em] break-words">{site}</dd>
            </div>
            <div className="grid gap-1">
              <dt className="text-sm font-semibold text-muted-foreground">{copy.me.roles}</dt>
              <dd>
                {roles.length === 0 ? (
                  <span className="text-muted-foreground">{copy.me.noRoles}</span>
                ) : (
                  <ul className="flex flex-wrap gap-2">
                    {roles.map((r) => (
                      <li key={r}>
                        <Badge variant="secondary">{roleLabel(r)}</Badge>
                      </li>
                    ))}
                  </ul>
                )}
              </dd>
            </div>
          </dl>
        </CardContent>
      </Card>
      {hasSiteRole(roles) && (
        <Card role="region" aria-labelledby="me-training" className={SOFT_CARD}>
          <CardContent className="grid gap-3">
            <h2 id="me-training" className="text-base leading-tight font-extrabold tracking-[-0.02em]">
              {copy.me.training}
            </h2>
            {/* Old data after a failed refetch: kept, with the failure shown. */}
            {people.isError && (
              <ErrorNotice
                message={`${copy.me.trainingFailed} ${userMessage(people.error)}`}
                onRetry={() => void people.refetch()}
              />
            )}
            {people.data === undefined ? (
              !people.isError && <p className="text-sm text-muted-foreground">{copy.me.trainingLoading}</p>
            ) : (
              <MyTraining view={people.data} me={actor} />
            )}
          </CardContent>
        </Card>
      )}
      <Card className={SOFT_CARD}>
        <CardContent className="grid gap-2">
          {hasSiteRole(roles) && (
            <Button asChild variant="outline" className={action}>
              <Link to={paths.isolations(site)}>{copy.me.isolations}</Link>
            </Button>
          )}
          {hasSiteRole(roles) && (
            <Button asChild variant="outline" className={action}>
              <Link to={paths.gas(site)}>{copy.me.gas}</Link>
            </Button>
          )}
          {hasSiteRole(roles) && (
            <Button asChild variant="outline" className={action}>
              <Link to={paths.people(site)}>{copy.me.people}</Link>
            </Button>
          )}
          {isSafetyManager(roles) && (
            <>
              <Button asChild variant="outline" className={action}>
                <Link to={paths.overrides(site)}>{copy.me.overrides}</Link>
              </Button>
              <Button asChild variant="outline" className={action}>
                <Link to={paths.areas(site)}>{copy.me.areas}</Link>
              </Button>
            </>
          )}
          {(sites.data?.length ?? 0) > 1 && (
            <Button asChild variant="outline" className={action}>
              <Link to={paths.sites}>{copy.shell.allSites}</Link>
            </Button>
          )}
          <Button className={action} onClick={() => void signOut()}>
            {copy.shell.signOut}
          </Button>
        </CardContent>
      </Card>
    </section>
  );
}

/**
 * Each course of the signed-in person: every course they have a record of
 * and every one missing for a role they hold, in words against the client
 * clock ("Expires in 12 days", "Expired on 3 March 2026", "Missing for gas
 * tester"). A course that no longer counts is said with an ink bar.
 */
function MyTraining({ view, me }: { view: PeopleView; me: string | null }) {
  const now = useNow();
  const person = me === null ? undefined : view.people.find((x) => x.actor === me);
  const courses = person === undefined ? [] : coursesOf(person, view.courses);
  if (person === undefined || courses.length === 0) {
    return <p className="text-sm text-muted-foreground">{copy.me.noTraining}</p>;
  }
  return (
    <ul className="grid gap-2">
      {courses.map((course) => {
        const standing = courseStanding(person, course, now);
        const missingFor = rolesMissing(person, course);
        const words =
          standing.state === "missing"
            ? missingFor.map((r) => copy.people.missingFor(r)).join(" · ") || copy.me.noTraining
            : stateWords(standing.record, now);
        const lapsed = standing.state !== "current" && standing.state !== "expiring";
        return (
          <li key={course} className="grid gap-0.5 rounded-xl bg-tile px-3.5 py-2.5 text-sm">
            <p className="font-bold">{courseName(view.courses, course)}</p>
            <p
              className={cn(
                lapsed && "border-l-4 border-foreground pl-2 font-extrabold",
                standing.state === "expiring" && "font-semibold",
              )}
            >
              {words}
            </p>
            {standing.state !== "missing" && missingFor.length > 0 && (
              <p className="text-xs font-semibold">{missingFor.map((r) => copy.people.missingFor(r)).join(" · ")}</p>
            )}
            {/* Ran out since the server answered: its roles are not yet in "missing for". */}
            {standing.state !== "missing" && lapsedSinceFetch(standing.record, now) && (
              <p className="text-xs font-semibold">{copy.people.rechecking}</p>
            )}
          </li>
        );
      })}
    </ul>
  );
}
