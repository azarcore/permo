// The phone's bottom navigation: Map, Check here, Permits, Me.

import { FileTextIcon, MapIcon, MapPinIcon, UserIcon, type LucideIcon } from "lucide-react";
import type { ReactNode } from "react";
import { NavLink } from "react-router";

import { Badge } from "@/components/ui/badge";

import { copy } from "../copy";
import { paths } from "./paths";

/** One tab: icon tile over label, at least 56 px tall; the current one is ink on a blue tile. */
function Tab({ to, icon: Icon, children }: { to: string; icon: LucideIcon; children: ReactNode }) {
  return (
    <NavLink
      to={to}
      className="group flex min-h-14 flex-1 flex-col items-center justify-center gap-0.5 rounded-xl text-xs font-semibold text-muted-foreground outline-none focus-visible:ring-[3px] focus-visible:ring-ring aria-[current=page]:text-foreground"
    >
      <span
        aria-hidden="true"
        className="grid h-7 w-10 place-items-center rounded-[9px] group-aria-[current=page]:bg-primary group-aria-[current=page]:text-primary-foreground"
      >
        <Icon className="size-5" />
      </span>
      <span className="flex items-center gap-1">{children}</span>
    </NavLink>
  );
}

export function TabBar({ site, openPermits = null }: { site: string; openPermits?: number | null }) {
  return (
    <nav
      className="fixed inset-x-0 bottom-0 z-40 flex gap-1 border-t bg-card px-2 pt-1 pb-[max(0.25rem,env(safe-area-inset-bottom))]"
      aria-label={copy.shell.tabs}
    >
      <Tab to={paths.map(site)} icon={MapIcon}>
        {copy.shell.map}
      </Tab>
      <Tab to={paths.check(site)} icon={MapPinIcon}>
        {copy.shell.check}
      </Tab>
      <Tab to={paths.permits(site)} icon={FileTextIcon}>
        {copy.shell.permits}
        {openPermits !== null && " "}
        {openPermits !== null && (
          <Badge className="h-4 min-w-4 px-1 text-[0.625rem] tabular-nums">{openPermits}</Badge>
        )}
      </Tab>
      <Tab to={paths.me(site)} icon={UserIcon}>
        {copy.shell.me}
      </Tab>
    </nav>
  );
}
