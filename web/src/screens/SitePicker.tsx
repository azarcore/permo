import { Link, Navigate, useLocation } from "react-router";

import { userMessage } from "../api/client";
import { paths } from "../app/paths";
import { useSites } from "../app/Shell";
import { copy, roleLabel } from "../copy";
import type { LeftSiteState } from "../live/LiveProvider";

/** Why the user was sent here from a site, if they were. */
function useLeftSiteNotice(): string | null {
  const state = useLocation().state as Partial<LeftSiteState> | null;
  return state?.notice === "noAccess" ? copy.sites.noAccess : null;
}

export function SitePicker() {
  const sites = useSites();
  const notice = useLeftSiteNotice();

  if (sites.isPending) {
    return (
      <main className="page" id="main">
        <p className="muted" role="status">
          {copy.sites.loading}
        </p>
      </main>
    );
  }
  if (sites.isError) {
    return (
      <main className="page" id="main">
        <div className="notice" role="alert">
          <p>{userMessage(sites.error)}</p>
          <button type="button" className="button" onClick={() => void sites.refetch()}>
            {copy.errors.retry}
          </button>
        </div>
      </main>
    );
  }
  const only = sites.data.length === 1 ? sites.data[0] : undefined;
  // With a notice, stay so it can be read.
  if (only !== undefined && notice === null) return <Navigate to={paths.map(only.site)} replace />;

  return (
    <main className="page" id="main">
      <header className="page__header">
        <span className="brand">{copy.appName}</span>
        <h1>{copy.sites.title}</h1>
      </header>
      {notice !== null && (
        <p className="notice" role="alert">
          {notice}
        </p>
      )}
      {sites.data.length === 0 ? (
        <p className="notice">{copy.sites.none}</p>
      ) : (
        <ul className="site-list">
          {sites.data.map((s) => (
            <li key={s.site}>
              <Link className="site-card" to={paths.map(s.site)}>
                <span className="site-card__name">{s.site}</span>
                <span className="visually-hidden">{copy.sites.rolesLabel}: </span>
                <span className="chips">
                  {(s.roles_of_caller.length > 0 ? s.roles_of_caller : [copy.sites.noRoles]).map((r) => (
                    <span className="chip" key={r}>
                      {s.roles_of_caller.length > 0 ? roleLabel(r) : r}
                    </span>
                  ))}
                </span>
              </Link>
            </li>
          ))}
        </ul>
      )}
    </main>
  );
}
