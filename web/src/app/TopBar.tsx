// The bar above every site screen: the breadcrumb (site / section / item),
// the search, the live status and the account avatar. On a phone: a menu
// button for the sidebar sheet, and the search behind an icon.

import { ChevronRightIcon, LogOutIcon, MenuIcon, SearchIcon, UserIcon } from "lucide-react";
import { Fragment, useState } from "react";
import { Link, useLocation } from "react-router";

import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Popover, PopoverContent, PopoverTrigger } from "@/components/ui/popover";
import { Separator } from "@/components/ui/separator";

import { useAuth } from "../api/auth";
import { useMembers } from "../api/queries";
import { useSite } from "../api/sites";
import { copy, roleLabel } from "../copy";
import { LiveIndicator } from "../live/LiveIndicator";
import { actorLabel } from "../people/ActorName";
import { BrandMark } from "./BrandMark";
import { SiteSearch } from "./SiteSearch";

const SECTIONS: Record<string, string> = {
  map: copy.shell.map,
  permits: copy.shell.permits,
  check: copy.shell.check,
  overrides: copy.shell.overrides,
  me: copy.shell.me,
  areas: copy.shell.areas,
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

/** "Ana Reyes" -> "AR"; null when there is no name to take them from. */
export function initials(name: string | null): string | null {
  if (name === null) return null;
  const letters = name
    .split(/\s+/)
    .filter((w) => /^\p{L}/u.test(w))
    .map((w) => w[0]?.toUpperCase() ?? "");
  if (letters.length === 0) return null;
  return (letters.length === 1 ? letters : [letters[0], letters[letters.length - 1]]).join("");
}

function AccountMenu({ site }: { site: string }) {
  const { actor, signOut } = useAuth();
  const members = useMembers(site);
  const siteQuery = useSite(site);
  // The name, never the id; nothing while the member list loads.
  const known = actor !== null && !members.isPending;
  const member = known ? members.data?.find((m) => m.actor === actor) : undefined;
  const short = initials(member?.name ?? null);
  const roles = siteQuery.data?.roles_of_caller ?? [];
  return (
    <Popover>
      <PopoverTrigger asChild>
        <Button
          variant="ghost"
          aria-label={copy.shell.account}
          // The initials are drawn from an attribute, not text, so the visible
          // label is the icon-button's name ("Account") for every reader.
          data-initials={short ?? undefined}
          className="size-9 rounded-full border bg-muted p-0 text-xs font-semibold text-foreground before:content-[attr(data-initials)] hover:bg-accent"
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
  );
}

export function TopBar({ site, phone, onMenu }: { site: string; phone: boolean; onMenu(): void }) {
  const [searching, setSearching] = useState(false);
  return (
    <header className="sticky top-0 z-30 border-b bg-background/90 backdrop-blur supports-[backdrop-filter]:bg-background/75">
      <div className="flex h-16 items-center gap-3 px-4 md:gap-4 md:px-8">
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
