// The phone's bottom navigation: Map, Check here, Permits, Me.

import { NavLink } from "react-router";

import { copy } from "../copy";
import { paths } from "./paths";

export function TabBar({ site, openPermits = null }: { site: string; openPermits?: number | null }) {
  return (
    <nav className="tabbar" aria-label={copy.shell.tabs}>
      <NavLink to={paths.map(site)}>{copy.shell.map}</NavLink>
      <NavLink to={paths.check(site)}>{copy.shell.check}</NavLink>
      <NavLink to={paths.permits(site)}>
        {copy.shell.permits}
        {openPermits !== null && " "}
        {openPermits !== null && <span className="count">{openPermits}</span>}
      </NavLink>
      <NavLink to={paths.me(site)}>{copy.shell.me}</NavLink>
    </nav>
  );
}
