// The site's left sidebar, on the page background (spec §2b): the brand,
// the "Workspace" sections and, at the bottom, a card naming the site with
// its levels and spaces. On a phone the same content sits in a sheet (see
// Shell). Manager items (Overrides, Areas) are shown to safety managers
// only, and Isolations and Gas tests to anyone with a role at the site, a
// convenience: the server re-checks every request. People (everyone's
// roles and training) is shown to anyone with a role at the site too.

import {
  FenceIcon,
  FileTextIcon,
  LayoutDashboardIcon,
  LifeBuoyIcon,
  LockIcon,
  MapIcon,
  MapPinIcon,
  SirenIcon,
  UsersIcon,
  WindIcon,
  type LucideIcon,
} from "lucide-react";
import type { ReactNode } from "react";
import { Link, NavLink } from "react-router";

import { Badge } from "@/components/ui/badge";

import { copy } from "../copy";
import { BrandMark } from "./BrandMark";
import { paths } from "./paths";

/** One section: an icon tile and a label; the current one is a raised white card. */
function Item({
  to,
  icon: Icon,
  end = false,
  onNavigate,
  children,
}: {
  to: string;
  icon: LucideIcon;
  end?: boolean;
  onNavigate?: () => void;
  children: ReactNode;
}) {
  return (
    <li>
      <NavLink
        to={to}
        end={end}
        onClick={onNavigate}
        className="group flex min-h-11 items-center gap-3 rounded-xl px-2.5 py-1.5 text-sm font-semibold text-muted-foreground outline-none transition-[color,background-color,box-shadow] hover:bg-card/70 hover:text-foreground focus-visible:ring-[3px] focus-visible:ring-ring aria-[current=page]:bg-card aria-[current=page]:text-foreground aria-[current=page]:shadow-raised"
      >
        <span
          aria-hidden="true"
          className="grid size-7 shrink-0 place-items-center rounded-[9px] bg-icon-tile text-muted-foreground group-aria-[current=page]:bg-primary group-aria-[current=page]:text-primary-foreground"
        >
          <Icon className="size-4" />
        </span>
        {children}
      </NavLink>
    </li>
  );
}

export function SidebarContent({
  site,
  siteName,
  siteStats,
  openPermits,
  manager,
  member = false,
  manySites,
  onNavigate,
}: {
  site: string;
  /** The site's name (its id while the model loads). */
  siteName: string;
  /** The model's levels and spaces; null while it loads (never a guessed 0). */
  siteStats: { levels: number; spaces: number } | null;
  /** Null while the permits load (never a guessed 0). */
  openPermits: number | null;
  /** The caller is a safety manager here (Overrides and Areas shown). */
  manager: boolean;
  /** The caller holds a role at the site (Isolations, Gas tests and People shown). */
  member?: boolean;
  manySites: boolean;
  /** Called after a link is followed (the phone sheet closes). */
  onNavigate?: () => void;
}) {
  return (
    <div className="flex h-full min-h-full flex-col gap-6 px-4 py-5">
      <div className="flex items-center gap-2.5 px-2 pt-1">
        <BrandMark />
        <span className="text-[1.0625rem] leading-tight font-extrabold tracking-[-0.02em]">{copy.appName}</span>
      </div>
      <nav aria-label={copy.shell.nav} className="grid gap-2">
        <p className="px-3 text-[0.6875rem] font-bold tracking-[0.08em] text-muted-foreground uppercase">
          {copy.shell.workspace}
        </p>
        <ul className="grid gap-1">
          <Item to={paths.overview(site)} icon={LayoutDashboardIcon} end onNavigate={onNavigate}>
            {copy.shell.overview}
          </Item>
          <Item to={paths.map(site)} icon={MapIcon} onNavigate={onNavigate}>
            {copy.shell.map}
          </Item>
          <Item to={paths.permits(site)} icon={FileTextIcon} onNavigate={onNavigate}>
            {copy.shell.permits}
            {openPermits !== null && " "}
            {openPermits !== null && (
              <Badge className="ml-auto h-5 min-w-5 px-2 text-[0.6875rem] font-bold tabular-nums">{openPermits}</Badge>
            )}
          </Item>
          <Item to={paths.check(site)} icon={MapPinIcon} onNavigate={onNavigate}>
            {copy.shell.check}
          </Item>
          {member && (
            <Item to={paths.isolations(site)} icon={LockIcon} onNavigate={onNavigate}>
              {copy.shell.isolations}
            </Item>
          )}
          {member && (
            <Item to={paths.gas(site)} icon={WindIcon} onNavigate={onNavigate}>
              {copy.shell.gas}
            </Item>
          )}
          {member && (
            <Item to={paths.people(site)} icon={UsersIcon} onNavigate={onNavigate}>
              {copy.shell.people}
            </Item>
          )}
          {manager && (
            <>
              <Item to={paths.overrides(site)} icon={SirenIcon} onNavigate={onNavigate}>
                {copy.shell.overrides}
              </Item>
              <Item to={paths.areas(site)} icon={FenceIcon} onNavigate={onNavigate}>
                {copy.shell.areas}
              </Item>
            </>
          )}
          <Item to={paths.help(site)} icon={LifeBuoyIcon} onNavigate={onNavigate}>
            {copy.shell.help}
          </Item>
        </ul>
      </nav>
      <div className="mt-auto grid gap-0.5 rounded-[14px] bg-card p-3 text-[0.8125rem] shadow-xs">
        <p className="truncate font-bold">
          <span className="sr-only">{copy.shell.siteLabel}: </span>
          {siteName}
        </p>
        {siteStats !== null && (
          <p className="text-muted-foreground">{copy.shell.siteStats(siteStats.levels, siteStats.spaces)}</p>
        )}
        {manySites && (
          <Link
            to={paths.sites}
            onClick={onNavigate}
            className="-mx-1 -mb-2 flex min-h-11 w-fit items-center rounded-xl px-1 text-xs font-semibold text-primary underline-offset-4 outline-none hover:underline focus-visible:ring-[3px] focus-visible:ring-ring"
          >
            {copy.shell.switchSite}
          </Link>
        )}
      </div>
    </div>
  );
}
