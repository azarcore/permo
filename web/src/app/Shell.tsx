// The frame around every site screen: site name, section nav, live status
// and the account menu.

import { Link, NavLink, Outlet, useParams } from "react-router";

import { useAuth } from "../api/auth";
import { userMessage } from "../api/client";
import { isSafetyManager, useSite, useSites } from "../api/sites";
import { copy } from "../copy";
import { LiveIndicator, NotLiveBanner } from "../live/LiveIndicator";
import { LiveProvider } from "../live/LiveProvider";
import { ErrorNotice } from "./ErrorNotice";
import { paths } from "./paths";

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
  // One live connection per open site; a new site gets a fresh one.
  return (
    <LiveProvider key={site} site={site}>
      <SiteFrame site={site} />
    </LiveProvider>
  );
}

function SiteFrame({ site }: { site: string }) {
  const siteQuery = useSite(site);
  const sites = useSites();
  // The report's readers (the server re-checks; a 403 is shown).
  const showOverrides = isSafetyManager(siteQuery.data?.roles_of_caller);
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
        <NotLiveBanner />
        {siteQuery.isPending && <p className="muted">{copy.shell.loadingSite}</p>}
        {siteQuery.isError && siteQuery.data === undefined && (
          <div className="notice" role="alert">
            <p>{userMessage(siteQuery.error)}</p>
            <button type="button" className="button" onClick={() => void siteQuery.refetch()}>
              {copy.errors.retry}
            </button>
          </div>
        )}
        {/* A failed background refetch keeps the screen (and any open
            dialog or form on it): the failure is a banner above it. */}
        {siteQuery.isError && siteQuery.data !== undefined && (
          <ErrorNotice
            message={copy.shell.siteRefreshFailed(userMessage(siteQuery.error))}
            onRetry={() => void siteQuery.refetch()}
          />
        )}
        {siteQuery.data !== undefined && <Outlet />}
      </main>
    </div>
  );
}
