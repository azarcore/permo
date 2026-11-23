// The frame around every site screen: site name, section nav, live status
// and the account menu.

import { ChevronDownIcon, UserIcon } from "lucide-react";
import type { ReactNode } from "react";
import { Link, NavLink, Outlet, useParams } from "react-router";

import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Popover, PopoverContent, PopoverTrigger } from "@/components/ui/popover";
import { Separator } from "@/components/ui/separator";
import { cn } from "@/lib/utils";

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

/** A section link in the top bar: a ghost button, filled while current. */
function NavItem({ to, children }: { to: string; children: ReactNode }) {
  return (
    <Button
      asChild
      variant="ghost"
      className="text-muted-foreground aria-[current=page]:bg-accent aria-[current=page]:text-foreground"
    >
      <NavLink to={to}>{children}</NavLink>
    </Button>
  );
}

function AccountMenu({ site }: { site: string }) {
  const { actor, signOut } = useAuth();
  const members = useMembers(site);
  return (
    <Popover>
      <PopoverTrigger asChild>
        <Button variant="ghost">
          <UserIcon aria-hidden="true" />
          {copy.shell.account}
          <ChevronDownIcon aria-hidden="true" className="text-muted-foreground" />
        </Button>
      </PopoverTrigger>
      <PopoverContent align="end" className="grid w-64 gap-3">
        {/* The name, never the id; nothing while the member list loads. */}
        {actor !== null && !members.isPending && (
          <>
            <p className="text-sm break-words text-muted-foreground">
              {copy.shell.signedInAs(actorLabel(members.data, actor))}
            </p>
            <Separator />
          </>
        )}
        <Button variant="outline" onClick={() => void signOut()}>
          {copy.shell.signOut}
        </Button>
      </PopoverContent>
    </Popover>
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
    <div className="min-h-svh bg-background">
      {/* Off screen (not 1 px) until focused: the phone check skips it. */}
      <a
        className="absolute -top-12 left-2 z-50 rounded-md border bg-background px-3 py-2 text-sm font-medium shadow-sm focus:top-2"
        href="#main"
      >
        {copy.shell.skipToContent}
      </a>
      <header className="sticky top-0 z-40 border-b bg-background/95 backdrop-blur supports-[backdrop-filter]:bg-background/80">
        <div className="mx-auto flex h-14 max-w-7xl items-center gap-4 px-4">
          <div className="flex min-w-0 items-baseline gap-3">
            <span className="text-sm font-semibold tracking-tight">{copy.appName}</span>
            <span className="truncate text-sm font-medium text-muted-foreground">
              <span className="sr-only">{copy.shell.siteLabel}: </span>
              {site}
            </span>
            {manySites && !phone && (
              <Link
                className="text-sm whitespace-nowrap text-muted-foreground underline-offset-4 hover:text-foreground hover:underline"
                to={paths.sites}
              >
                {copy.shell.allSites}
              </Link>
            )}
          </div>
          {!phone && (
            <nav className="flex flex-1 items-center gap-1" aria-label={copy.shell.nav}>
              <NavItem to={paths.map(site)}>{copy.shell.map}</NavItem>
              <NavItem to={paths.permits(site)}>
                {copy.shell.permits}
                {openPermits !== null && " "}
                {openPermits !== null && <Badge className="tabular-nums">{openPermits}</Badge>}
              </NavItem>
              <NavItem to={paths.check(site)}>{copy.shell.check}</NavItem>
              {showOverrides && <NavItem to={paths.overrides(site)}>{copy.shell.overrides}</NavItem>}
            </nav>
          )}
          <div className="ml-auto flex items-center gap-2">
            <LiveIndicator />
            {!phone && <AccountMenu site={site} />}
          </div>
        </div>
      </header>
      <main
        id="main"
        tabIndex={-1}
        className={cn(
          "mx-auto max-w-7xl px-4 py-6 focus:outline-none",
          // Room for the fixed tab bar.
          phone && "pb-[calc(3.5rem+1.5rem+env(safe-area-inset-bottom))]",
        )}
      >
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
