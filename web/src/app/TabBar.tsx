// The phone's bottom navigation: Map, Check here, Permits, Me.

import { FileTextIcon, MapIcon, MapPinIcon, UserIcon, type LucideIcon } from "lucide-react";
import type { ReactNode } from "react";
import { NavLink } from "react-router";

import { Badge } from "@/components/ui/badge";

import { copy } from "../copy";
import { paths } from "./paths";

/** One tab: icon over label, at least 56 px tall; the current one is ink. */
function Tab({ to, icon: Icon, children }: { to: string; icon: LucideIcon; children: ReactNode }) {
  return (
    <NavLink
      to={to}
      className="flex min-h-14 flex-1 flex-col items-center justify-center gap-0.5 border-t-2 border-transparent text-xs font-medium text-muted-foreground outline-none focus-visible:ring-[3px] focus-visible:ring-ring/50 aria-[current=page]:border-primary aria-[current=page]:text-foreground"
    >
      <Icon aria-hidden="true" className="size-5" />
      <span className="flex items-center gap-1">{children}</span>
    </NavLink>
  );
}

export function TabBar({ site, openPermits = null }: { site: string; openPermits?: number | null }) {
  return (
    <nav
      className="fixed inset-x-0 bottom-0 z-40 flex border-t bg-background pb-[env(safe-area-inset-bottom)]"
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
