// "Me": who is signed in, on which site, with which roles. The phone's
// stand-in for the desktop account menu.

import { Link, useParams } from "react-router";

import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Card, CardContent } from "@/components/ui/card";

import { useAuth } from "../api/auth";
import { useMembers } from "../api/queries";
import { hasSiteRole, isSafetyManager, useSite, useSites } from "../api/sites";
import { PageHeader } from "../app/PageHeader";
import { paths } from "../app/paths";
import { SOFT_CARD } from "../app/soft";
import { actorLabel } from "../people/ActorName";
import { copy, roleLabel } from "../copy";

export function Me() {
  const { site = "" } = useParams();
  const { actor, signOut } = useAuth();
  const members = useMembers(site);
  const siteQuery = useSite(site);
  const sites = useSites();
  // The name, never the id; nothing while the member list loads.
  const shownName = actor === null || members.isPending ? "" : actorLabel(members.data, actor);
  const roles = siteQuery.data?.roles_of_caller ?? [];

  // At least 48 px tall: every phone control is a 44 px target or more.
  const action = "h-12 w-full font-bold";

  return (
    <section className="mx-auto grid max-w-md gap-4" aria-labelledby="me-title">
      <PageHeader titleId="me-title" title={copy.me.title} />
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
