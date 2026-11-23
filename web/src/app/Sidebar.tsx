// The site's left sidebar: the brand and site, then the "Workspace"
// sections. On a phone the same content sits in a sheet (see Shell).
// Manager items (Overrides, Areas) are shown to safety managers only, a
// convenience: the server re-checks every request.

import {
  FenceIcon,
  FileTextIcon,
  LayoutDashboardIcon,
  MapIcon,
  MapPinIcon,
  SirenIcon,
  type LucideIcon,
} from "lucide-react";
import type { ReactNode } from "react";
import { Link, NavLink } from "react-router";

import { Badge } from "@/components/ui/badge";

import { copy } from "../copy";
import { paths } from "./paths";

/** The brand mark: a blue rounded square with "P". */
export function BrandMark() {
  return (
    <span
      aria-hidden="true"
      className="grid size-8 shrink-0 place-items-center rounded-lg bg-primary text-base font-bold text-primary-foreground shadow-sm shadow-primary/30"
    >
      P
    </span>
  );
}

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
        className="group flex h-9 items-center gap-3 rounded-lg px-3 text-sm font-medium text-muted-foreground outline-none transition-colors hover:bg-muted hover:text-foreground focus-visible:ring-[3px] focus-visible:ring-ring/50 aria-[current=page]:bg-accent aria-[current=page]:text-accent-foreground"
      >
        <Icon aria-hidden="true" className="size-4 shrink-0 text-muted-foreground group-aria-[current=page]:text-primary" />
        {children}
      </NavLink>
    </li>
  );
}

export function SidebarContent({
  site,
  openPermits,
  manager,
  manySites,
  onNavigate,
}: {
  site: string;
  /** Null while the permits load (never a guessed 0). */
  openPermits: number | null;
  /** The caller is a safety manager here (Overrides and Areas shown). */
  manager: boolean;
  manySites: boolean;
  /** Called after a link is followed (the phone sheet closes). */
  onNavigate?: () => void;
}) {
  return (
    <div className="flex h-full flex-col gap-8 px-4 py-5">
      <div className="flex items-start gap-3 px-1">
        <BrandMark />
        <div className="grid min-w-0 gap-0.5">
          <span className="text-[0.9375rem] leading-tight font-semibold tracking-tight">{copy.appName}</span>
          <span className="truncate text-xs text-muted-foreground">
            <span className="sr-only">{copy.shell.siteLabel}: </span>
            {site}
          </span>
          {manySites && (
            <Link
              to={paths.sites}
              onClick={onNavigate}
              className="w-fit text-xs font-medium text-primary underline-offset-4 hover:underline"
            >
              {copy.shell.switchSite}
            </Link>
          )}
        </div>
      </div>
      <nav aria-label={copy.shell.nav} className="grid gap-2">
        <p className="px-3 text-[0.6875rem] font-semibold tracking-[0.08em] text-muted-foreground uppercase">
          {copy.shell.workspace}
        </p>
        <ul className="grid gap-0.5">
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
              <Badge variant="secondary" className="ml-auto h-5 min-w-5 px-1.5 tabular-nums">
                {openPermits}
              </Badge>
            )}
          </Item>
          <Item to={paths.check(site)} icon={MapPinIcon} onNavigate={onNavigate}>
            {copy.shell.check}
          </Item>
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
        </ul>
      </nav>
    </div>
  );
}
