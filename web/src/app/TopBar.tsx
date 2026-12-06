// The bar at the top of the white canvas: the breadcrumb (site / section /
// item), the soft search field, the live status and the account avatar with
// the caller's name (roles are in its menu). On a phone: a menu button for the sidebar
// sheet, and the search behind an icon.

import { ChevronRightIcon, LogOutIcon, MenuIcon, SearchIcon, UserIcon } from "lucide-react";
import { Fragment, useState } from "react";
import { Link, useLocation } from "react-router";

import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Popover, PopoverContent, PopoverTrigger } from "@/components/ui/popover";
import { Separator } from "@/components/ui/separator";
import { cn } from "@/lib/utils";

import { useAuth } from "../api/auth";
import { useMembers } from "../api/queries";
import { useSite } from "../api/sites";
import { copy, roleLabel } from "../copy";
import { LiveIndicator } from "../live/LiveIndicator";
import { articleById } from "../help/articles";
import { actorLabel } from "../people/ActorName";
import { initials } from "../screens/overviewText";
import { BrandMark } from "./BrandMark";
import { SiteSearch } from "./SiteSearch";

const SECTIONS: Record<string, string> = {
  map: copy.shell.map,
  permits: copy.shell.permits,
  check: copy.shell.check,
  overrides: copy.shell.overrides,
  me: copy.shell.me,
  areas: copy.shell.areas,
  isolations: copy.shell.isolations,
  gas: copy.shell.gas,
  people: copy.shell.people,
  help: copy.shell.help,
};

interface Crumb {
  label: string;
  /** Absent: the current page. */
  to?: string;
}

/** Site / section / item, from the address ("demo / Permits / GAS-1"). */
export function crumbsFor(pathname: string): Crumb[] {
  const parts = pathname.split("/").filter((p) => p !== "");
  if (parts[0] !== "sites" || parts[1] === undefined) return [];
  const decode = (s: string) => {
    try {
      return decodeURIComponent(s);
    } catch {
      return s;
    }
  };
  const [, siteSeg, section, item] = parts;
  const base = `/sites/${siteSeg}`;
  const site: Crumb = { label: decode(siteSeg), to: base };
  if (section === undefined) return [site, { label: copy.shell.overview }];
  const name = SECTIONS[section] ?? decode(section);
  if (item === undefined) return [site, { label: name }];
  if (section === "help") {
    // An article is named by its title, never its id; an unknown one by the section alone.
    const title = articleById(decode(item))?.title;
    return title === undefined ? [site, { label: name }] : [site, { label: name, to: `${base}/help` }, { label: title }];
  }
  return [site, { label: name, to: `${base}/${section}` }, { label: decode(item) }];
}

function Breadcrumb() {
  const { pathname } = useLocation();
  const crumbs = crumbsFor(pathname);
  return (
    <nav aria-label={copy.shell.breadcrumb} className="min-w-0">
      <ol className="flex min-w-0 items-center gap-1.5 text-sm">
        {crumbs.map((c, i) => {
          const last = i === crumbs.length - 1;
          return (
            <Fragment key={`${i}-${c.label}`}>
              {/* On a phone only the current page is named. */}
              <li className={last ? "min-w-0" : "max-md:hidden"}>
                {c.to === undefined ? (
                  <span aria-current="page" className="block truncate font-medium text-foreground">
                    {c.label}
                  </span>
                ) : (
                  <Link
                    to={c.to}
                    className="block truncate text-muted-foreground underline-offset-4 hover:text-foreground hover:underline"
                  >
                    {c.label}
                  </Link>
                )}
              </li>
              {!last && (
                <li aria-hidden="true" className="text-muted-foreground/60 max-md:hidden">
                  <ChevronRightIcon className="size-3.5" />
                </li>
              )}
            </Fragment>
          );
        })}
      </ol>
    </nav>
  );
}

/** The Overview's initials ("Alice (requester)" -> "AR"); null when there are none to take. */
function avatarInitials(name: string | null): string | null {
  if (name === null) return null;
  const short = initials(name);
  return short === "?" ? null : short;
}

function AccountMenu({ site }: { site: string }) {
  const { actor, signOut } = useAuth();
  const members = useMembers(site);
  const siteQuery = useSite(site);
  // The name, never the id; nothing while the member list loads.
  const known = actor !== null && !members.isPending;
  const member = known ? members.data?.find((m) => m.actor === actor) : undefined;
  const short = avatarInitials(member?.name ?? null);
  const roles = siteQuery.data?.roles_of_caller ?? [];
  const name = member?.name ?? null;
  return (
    <div className="flex items-center gap-2.5">
      <Popover>
        <PopoverTrigger asChild>
          <Button
            variant="ghost"
            aria-label={copy.shell.account}
            // The initials are drawn from an attribute, not text, so the visible
            // label is the icon-button's name ("Account") for every reader.
            data-initials={short ?? undefined}
            className="size-11 rounded-full bg-primary p-0 text-xs font-bold text-primary-foreground before:content-[attr(data-initials)] hover:bg-primary/90 hover:text-primary-foreground"
          >
            {short === null && <UserIcon aria-hidden="true" />}
          </Button>
        </PopoverTrigger>
        <PopoverContent align="end" className="grid w-72 gap-3">
          {known && (
            <p className="text-sm font-medium break-words">{copy.shell.signedInAs(actorLabel(members.data, actor))}</p>
          )}
          <div className="grid gap-1.5">
            <p className="text-xs text-muted-foreground">{copy.me.roles}</p>
            {roles.length === 0 ? (
              <p className="text-sm text-muted-foreground">{copy.me.noRoles}</p>
            ) : (
              <ul className="flex flex-wrap gap-1.5">
                {roles.map((r) => (
                  <li key={r}>
                    <Badge variant="secondary">{roleLabel(r)}</Badge>
                  </li>
                ))}
              </ul>
            )}
          </div>
          <Separator />
          <Button variant="outline" onClick={() => void signOut()}>
            <LogOutIcon aria-hidden="true" />
            {copy.shell.signOut}
          </Button>
        </PopoverContent>
      </Popover>
      {/* The name only (a display name may already carry the role; roles are
          in the menu), never the id; nothing while the members load. */}
      {name !== null && (
        <span className="hidden max-w-48 truncate text-[0.8125rem] font-semibold lg:block">
          {name}
        </span>
      )}
    </div>
  );
}

export function TopBar({ site, phone, onMenu }: { site: string; phone: boolean; onMenu(): void }) {
  const [searching, setSearching] = useState(false);
  return (
    <header
      className={cn(
        "sticky top-0 z-30 bg-card/90 backdrop-blur supports-[backdrop-filter]:bg-card/75",
        phone ? "border-b" : "rounded-t-3xl",
      )}
    >
      <div className="flex h-16 items-center gap-3 px-4 md:h-[4.5rem] md:gap-4 md:px-8">
        {phone && (
          <>
            <Button variant="ghost" size="icon" aria-label={copy.shell.menu} onClick={onMenu} className="-ml-2 size-11">
              <MenuIcon aria-hidden="true" className="size-5" />
            </Button>
            <BrandMark size={28} labelled />
          </>
        )}
        <Breadcrumb />
        <div className="ml-auto flex items-center gap-2 md:gap-3">
          {phone ? (
            <Button
              variant="ghost"
              size="icon"
              aria-label={copy.shell.openSearch}
              aria-expanded={searching}
              onClick={() => setSearching((s) => !s)}
              className="size-11"
            >
              <SearchIcon aria-hidden="true" className="size-5" />
            </Button>
          ) : (
            <SiteSearch site={site} className="w-64 lg:w-80" />
          )}
          <LiveIndicator />
          {!phone && <AccountMenu site={site} />}
        </div>
      </div>
      {phone && searching && (
        <div className="border-t px-4 py-3">
          <SiteSearch site={site} autoFocus onDone={() => setSearching(false)} />
        </div>
      )}
    </header>
  );
}
