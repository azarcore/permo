import { ChevronRightIcon } from "lucide-react";
import { useEffect, useState, type ReactNode } from "react";
import { Link, Navigate, useLocation, useNavigate } from "react-router";

import { Badge } from "@/components/ui/badge";
import { Card } from "@/components/ui/card";
import { cn } from "@/lib/utils";

import { userMessage } from "../api/client";
import { useSites } from "../api/sites";
import { ErrorNotice, Notice } from "../app/Notice";
import { PageHeader } from "../app/PageHeader";
import { paths } from "../app/paths";
import { SOFT_CARD } from "../app/soft";
import { BrandMark } from "../app/BrandMark";
import { copy, roleLabel } from "../copy";
import type { LeftSiteState } from "../live/LiveProvider";

/**
 * Why the user was sent here from a site, if they were. Kept for this visit
 * only: the history entry's state is cleared so a reload does not repeat it.
 */
function useLeftSiteNotice(): string | null {
  const location = useLocation();
  const navigate = useNavigate();
  const state = location.state as Partial<LeftSiteState> | null;
  const [notice] = useState(() => (state?.notice === "noAccess" ? copy.sites.noAccess : null));
  const hasState = state !== null && state !== undefined;
  useEffect(() => {
    if (hasState) navigate(location.pathname + location.search, { replace: true, state: null });
  }, [hasState, navigate, location.pathname, location.search]);
  return notice;
}

/** The picker's page: a white rounded card on the soft grey page, outside the site shell. */
function Page({ children }: { children: ReactNode }) {
  return (
    <main className="min-h-dvh bg-canvas px-4 py-10" id="main">
      <div className="mx-auto grid w-full max-w-xl gap-6 rounded-3xl bg-card p-5 shadow-canvas sm:p-8">{children}</div>
    </main>
  );
}

export function SitePicker() {
  const sites = useSites();
  const notice = useLeftSiteNotice();

  if (sites.isPending) {
    return (
      <Page>
        <p className="text-sm text-muted-foreground" role="status">
          {copy.sites.loading}
        </p>
      </Page>
    );
  }
  if (sites.isError) {
    return (
      <Page>
        <ErrorNotice message={userMessage(sites.error)} onRetry={() => void sites.refetch()} />
      </Page>
    );
  }
  const only = sites.data.length === 1 ? sites.data[0] : undefined;
  // With a notice, stay so it can be read.
  if (only !== undefined && notice === null) return <Navigate to={paths.map(only.site)} replace />;

  return (
    <Page>
      <span className="flex items-center gap-2.5">
        <BrandMark />
        <span className="text-base font-extrabold tracking-[-0.02em]">{copy.appName}</span>
      </span>
      <PageHeader title={copy.sites.title} />
      {notice !== null && (
        <Notice tone="problem" role="alert">
          {notice}
        </Notice>
      )}
      {sites.data.length === 0 ? (
        <Notice>{copy.sites.none}</Notice>
      ) : (
        <Card className={cn(SOFT_CARD, "gap-0 overflow-hidden py-0")}>
          <ul className="divide-y divide-hairline">
            {sites.data.map((s) => (
              <li key={s.site}>
                <Link
                  className="group flex min-h-14 items-center gap-3 px-5 py-3.5 text-foreground no-underline outline-none hover:bg-tile focus-visible:bg-accent focus-visible:ring-[3px] focus-visible:ring-ring focus-visible:ring-inset"
                  to={paths.map(s.site)}
                >
                  <span className="grid min-w-0 flex-1 gap-1.5">
                    <span className="font-extrabold tracking-[-0.01em] break-words">{s.site}</span>
                    <span className="sr-only">{copy.sites.rolesLabel}: </span>
                    <span className="flex flex-wrap gap-1.5">
                      {(s.roles_of_caller.length > 0 ? s.roles_of_caller : [copy.sites.noRoles]).map((r) => (
                        <Badge variant="secondary" key={r}>
                          {s.roles_of_caller.length > 0 ? roleLabel(r) : r}
                        </Badge>
                      ))}
                    </span>
                  </span>
                  <ChevronRightIcon
                    aria-hidden="true"
                    className="size-4 shrink-0 text-muted-foreground group-hover:text-foreground"
                  />
                </Link>
              </li>
            ))}
          </ul>
        </Card>
      )}
    </Page>
  );
}
