// "Me": who is signed in, on which site, with which roles. The phone's
// stand-in for the desktop account menu.

import { Link, useParams } from "react-router";

import { useAuth } from "../api/auth";
import { useMembers } from "../api/queries";
import { isSafetyManager, useSite, useSites } from "../api/sites";
import { paths } from "../app/paths";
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

  return (
    <section className="screen me" aria-labelledby="me-title">
      <h1 id="me-title">{copy.me.title}</h1>
      <dl className="me__facts">
        <dt>{copy.me.name}</dt>
        <dd className="me__name">{shownName}</dd>
        <dt>{copy.me.site}</dt>
        <dd className="me__site">{site}</dd>
        <dt>{copy.me.roles}</dt>
        <dd>
          {roles.length === 0 ? (
            <span className="muted">{copy.me.noRoles}</span>
          ) : (
            <ul className="me__roles">
              {roles.map((r) => (
                <li key={r}>{roleLabel(r)}</li>
              ))}
            </ul>
          )}
        </dd>
      </dl>
      <div className="me__actions">
        {isSafetyManager(roles) && (
          <>
            <Link className="button" to={paths.overrides(site)}>
              {copy.me.overrides}
            </Link>
            <Link className="button" to={paths.areas(site)}>
              {copy.me.areas}
            </Link>
          </>
        )}
        {(sites.data?.length ?? 0) > 1 && (
          <Link className="button" to={paths.sites}>
            {copy.shell.allSites}
          </Link>
        )}
        <button type="button" className="button" onClick={() => void signOut()}>
          {copy.shell.signOut}
        </button>
      </div>
    </section>
  );
}
