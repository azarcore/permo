// The frame around every site screen: site name, section nav, live status
// and the account menu.

import { Link, NavLink, Outlet, useParams } from "react-router";

import { useAuth } from "../api/auth";
import { userMessage } from "../api/client";
import { useMembers, usePermits } from "../api/queries";
import { isSafetyManager, useSite, useSites } from "../api/sites";
import { actorLabel } from "../people/ActorName";
import { ENDED_STATES } from "../permits/lifecycle";
import { copy } from "../copy";
import { LiveIndicator, NotLiveBanner } from "../live/LiveIndicator";
import { LiveProvider } from "../live/LiveProvider";
import { ErrorNotice } from "./ErrorNotice";
import { paths } from "./paths";
import { TabBar } from "./TabBar";
import { PHONE, useMediaQuery } from "./useMediaQuery";


function AccountMenu({ site }: { site: string }) {
  const { actor, signOut } = useAuth();
  const members = useMembers(site);
  return (
    <details className="account">
      <summary className="button button--quiet">{copy.shell.account}</summary>
      <div className="account__panel">
        {/* The name, never the id; nothing while the member list loads. */}
        {actor !== null && !members.isPending && (
          <p className="muted small">{copy.shell.signedInAs(actorLabel(members.data, actor))}</p>
        )}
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
  const phone = useMediaQuery(PHONE);
  const permits = usePermits(site);
  // Nothing while loading (or after a failed first load): never a guessed 0.
  const openPermits =
    permits.data === undefined ? null : permits.data.filter((p) => !ENDED_STATES.has(p.state)).length;

  return (
    <div className={phone ? "shell shell--phone" : "shell"}>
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
          {manySites && !phone && (
            <Link className="small" to={paths.sites}>
              {copy.shell.allSites}
            </Link>
          )}
        </div>
        {!phone && (
          <nav className="shell__nav" aria-label={copy.shell.nav}>
            <NavLink to={paths.map(site)}>{copy.shell.map}</NavLink>
            <NavLink to={paths.permits(site)}>
              {copy.shell.permits}
              {openPermits !== null && " "}
              {openPermits !== null && <span className="count">{openPermits}</span>}
            </NavLink>
            <NavLink to={paths.check(site)}>{copy.shell.check}</NavLink>
            {showOverrides && <NavLink to={paths.overrides(site)}>{copy.shell.overrides}</NavLink>}
          </nav>
        )}
        <div className="shell__tools">
          <LiveIndicator />
          {!phone && <AccountMenu site={site} />}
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
      {phone && <TabBar site={site} openPermits={openPermits} />}
    </div>
  );
}
