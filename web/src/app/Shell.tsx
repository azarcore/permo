// The frame around every site screen ("Soft product", spec §2b): the left
// sidebar on the soft grey page (a sheet on a phone), and the top bar and the
// screen inside a white rounded canvas inset 20 px from the page. Under
// 768 px the canvas is full-bleed and phones also get the bottom tab bar.

import { useState } from "react";
import { Outlet, useParams } from "react-router";

import { Button } from "@/components/ui/button";
import { Sheet, SheetContent, SheetTitle } from "@/components/ui/sheet";
import { cn } from "@/lib/utils";

import { userMessage } from "../api/client";
import { useModel, usePermits, useSiteName } from "../api/queries";
import { hasSiteRole, isSafetyManager, useSite, useSites } from "../api/sites";
import { roomSpaces } from "../map/plan";
import { ENDED_STATES } from "../permits/lifecycle";
import { copy } from "../copy";
import { NotLiveBanner } from "../live/LiveIndicator";
import { LiveProvider } from "../live/LiveProvider";
import { ErrorNotice } from "./Notice";
import { SidebarContent } from "./Sidebar";
import { TabBar } from "./TabBar";
import { TopBar } from "./TopBar";
import { PHONE, useMediaQuery } from "./useMediaQuery";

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
  // The manager items' readers (the server re-checks; a 403 is shown).
  const manager = isSafetyManager(siteQuery.data?.roles_of_caller);
  const member = hasSiteRole(siteQuery.data?.roles_of_caller);
  const manySites = (sites.data?.length ?? 0) > 1;
  const phone = useMediaQuery(PHONE);
  const [menuOpen, setMenuOpen] = useState(false);
  const permits = usePermits(site);
  const siteName = useSiteName(site);
  const model = useModel(site);
  // Nothing while the model loads: never a guessed 0.
  const siteStats =
    model.data === undefined
      ? null
      : {
          levels: model.data.spaces.filter((s) => s.level).length,
          // The same rooms the plans draw and the map summary counts.
          spaces: roomSpaces(model.data.spaces).length,
        };
  // Nothing while loading (or after a failed first load): never a guessed 0.
  const openPermits =
    permits.data === undefined ? null : permits.data.filter((p) => !ENDED_STATES.has(p.state)).length;

  const sidebar = (onNavigate?: () => void) => (
    <SidebarContent
      site={site}
      siteName={siteName}
      siteStats={siteStats}
      openPermits={openPermits}
      manager={manager}
      member={member}
      manySites={manySites}
      onNavigate={onNavigate}
    />
  );

  return (
    <div className="min-h-svh bg-canvas">
      {/* Off screen (not 1 px) until focused: the phone check skips it. */}
      <a
        className="absolute -top-12 left-2 z-50 rounded-xl border bg-background px-3 py-2 text-sm font-medium shadow-sm focus:top-2"
        href="#main"
      >
        {copy.shell.skipToContent}
      </a>
      {phone ? (
        <Sheet open={menuOpen} onOpenChange={setMenuOpen}>
          <SheetContent side="left" className="w-72 gap-0 overflow-y-auto bg-canvas p-0" aria-describedby={undefined}>
            <SheetTitle className="sr-only">{copy.shell.menu}</SheetTitle>
            {sidebar(() => setMenuOpen(false))}
          </SheetContent>
        </Sheet>
      ) : (
        <aside className="fixed inset-y-0 left-0 z-40 w-60 overflow-y-auto bg-canvas">{sidebar()}</aside>
      )}
      <div className={cn("flex min-h-svh flex-col", !phone && "py-5 pr-5 pl-62")}>
        <div
          data-canvas
          className={cn(
            "flex flex-1 flex-col bg-card",
            // Full-bleed on a phone; a lifted white canvas otherwise.
            !phone && "rounded-3xl shadow-canvas",
          )}
        >
          <TopBar site={site} phone={phone} onMenu={() => setMenuOpen(true)} />
          <main
            id="main"
            tabIndex={-1}
            className={cn(
              "mx-auto grid w-full max-w-[100rem] flex-1 grid-cols-[minmax(0,1fr)] content-start gap-6 px-4 py-6 focus:outline-none md:px-8 md:pt-4 md:pb-8",
              // Room for the fixed tab bar.
              phone && "pb-[calc(3.5rem+1.5rem+env(safe-area-inset-bottom))]",
            )}
          >
            <NotLiveBanner />
            {siteQuery.isPending && <p className="text-sm text-muted-foreground">{copy.shell.loadingSite}</p>}
            {siteQuery.isError && siteQuery.data === undefined && (
              <div role="alert" className="grid gap-3 rounded-2xl border bg-card p-4 text-sm">
                <p>{userMessage(siteQuery.error)}</p>
                <Button variant="outline" className="w-fit" onClick={() => void siteQuery.refetch()}>
                  {copy.errors.retry}
                </Button>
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
      </div>
      {phone && <TabBar site={site} openPermits={openPermits} />}
    </div>
  );
}
