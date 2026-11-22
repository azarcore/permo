import { useEffect, useState } from "react";
import { Link, Navigate, useLocation, useNavigate } from "react-router";

import { userMessage } from "../api/client";
import { useSites } from "../api/sites";
import { paths } from "../app/paths";
import { copy, roleLabel } from "../copy";
import type { LeftSiteState } from "../live/LiveProvider";

/**
 * Why the user was sent here from a site, if they were. Kept for this visit
 * only: the history entry's state is cleared so a reload does not repeat it.
 */
function useLeftSiteNotice(): string | null {
  const location = useLocation();
  const navigate = useNavigate();
  const state = location.state as Partial<LeftSiteState> | null;
  const [notice] = useState(() => (state?.notice === "noAccess" ? copy.sites.noAccess : null));
  const hasState = state !== null && state !== undefined;
  useEffect(() => {
    if (hasState) navigate(location.pathname + location.search, { replace: true, state: null });
  }, [hasState, navigate, location.pathname, location.search]);
  return notice;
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
