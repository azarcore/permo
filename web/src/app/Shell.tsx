// The frame around every site screen: site name, section nav, live status
// and the account menu.

import { useQuery } from "@tanstack/react-query";
import { Link, NavLink, Outlet, useParams } from "react-router";

import { useAuth } from "../api/auth";
import { api, apiPath, userMessage, type SiteListItem, type SiteView } from "../api/client";
import { copy } from "../copy";
import { paths } from "./paths";

/** Roles that may read the overrides report (the server re-checks). */
const OVERRIDE_READERS = ["site-admin", "area-authority"];

export function useSites() {
  return useQuery({
    queryKey: ["sites"],
    queryFn: ({ signal }) => api.get<SiteListItem[]>("/api/sites", { signal }),
  });
}

function LiveIndicator() {
  // Placeholder until the site stream exists: honest "not live", never green.
  return (
    <span className="live live--off" title={copy.shell.notLiveHint}>
      <span className="live__dot" aria-hidden="true" />
      {copy.shell.notLive}
      <span className="visually-hidden">. {copy.shell.notLiveHint}</span>
    </span>
  );
}

function AccountMenu() {
  const { actor, signOut } = useAuth();
  return (
    <details className="account">
      <summary className="button button--quiet">{copy.shell.account}</summary>
      <div className="account__panel">
        {actor !== null && <p className="muted mono small">{copy.shell.signedInAs(actor)}</p>}
        <button type="button" className="button" onClick={() => void signOut()}>
          {copy.shell.signOut}
        </button>
      </div>
    </details>
  );
}

export function Shell() {
  const { site = "" } = useParams();
  const siteQuery = useQuery({
    queryKey: ["site", site],
    queryFn: ({ signal }) => api.get<SiteView>(apiPath`/api/sites/${site}`, { signal }),
  });
  const sites = useSites();
  const roles = siteQuery.data?.roles_of_caller ?? [];
  const showOverrides = roles.some((r) => OVERRIDE_READERS.includes(r));
  const manySites = (sites.data?.length ?? 0) > 1;

  return (
    <div className="shell">
      <a className="skip-link" href="#main">
        {copy.shell.skipToContent}
      </a>
      <header className="shell__header">
        <div className="shell__brand">
          <span className="brand">{copy.appName}</span>
          <span className="shell__site">
            <span className="visually-hidden">{copy.shell.siteLabel}: </span>
            {site}
          </span>
          {manySites && (
            <Link className="small" to={paths.sites}>
              {copy.shell.allSites}
            </Link>
          )}
        </div>
        <nav className="shell__nav" aria-label={copy.shell.nav}>
          <NavLink to={paths.map(site)}>{copy.shell.map}</NavLink>
          <NavLink to={paths.permits(site)}>{copy.shell.permits}</NavLink>
          <NavLink to={paths.check(site)}>{copy.shell.check}</NavLink>
          {showOverrides && <NavLink to={paths.overrides(site)}>{copy.shell.overrides}</NavLink>}
        </nav>
        <div className="shell__tools">
          <LiveIndicator />
          <AccountMenu />
        </div>
      </header>
      <main id="main" className="shell__main" tabIndex={-1}>
        {siteQuery.isPending && <p className="muted">{copy.shell.loadingSite}</p>}
        {siteQuery.isError && (
          <div className="notice" role="alert">
            <p>{userMessage(siteQuery.error)}</p>
            <button type="button" className="button" onClick={() => void siteQuery.refetch()}>
              {copy.errors.retry}
            </button>
          </div>
        )}
        {siteQuery.isSuccess && <Outlet />}
      </main>
    </div>
  );
}
