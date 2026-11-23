// The site home: four numbers (open permits, permits waiting on you, active
// overrides, closed areas) and the two lists behind them. These are counts
// of what the server sent, never verdicts: nothing here is green, amber or
// red, and nothing is counted before its data has loaded.

import { ChevronRightIcon, MapIcon, MapPinIcon } from "lucide-react";
import { useMemo, type ReactNode } from "react";
import { Link, useParams } from "react-router";

import { Button } from "@/components/ui/button";
import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card";

import { userMessage } from "../api/client";
import { keys } from "../api/keys";
import { useAreas, usePermits, useSiteName, type AreaView, type PermitView } from "../api/queries";
import { ErrorNotice } from "../app/Notice";
import { PageHeader } from "../app/PageHeader";
import { paths } from "../app/paths";
import { copy, stateName } from "../copy";
import { useShownCurrent } from "../live/LiveProvider";
import { Countdown } from "../override/Countdown";
import { ENDED_STATES, isWaitingOnCaller } from "../permits/lifecycle";
import { usePermitTitle } from "../permits/usePermitTitle";

/** An override the server reports in effect. */
export function overrideInEffect(p: PermitView): boolean {
  return p.override != null && p.state === "active_overridden";
}

/** A closed area whose window covers `now`. */
export function closedNow(a: AreaView, now: number): boolean {
  const start = Date.parse(a.window.start);
  const end = a.window.end == null ? Infinity : Date.parse(a.window.end);
  return start <= now && now < end;
}

/** A number card's value: a count, or null while loading, or "failed" when its data did not load. */
type StatValue = number | null | "failed";

function Stat({ label, value, hint }: { label: string; value: StatValue; hint: string }) {
  const id = `stat-${label.replace(/\W+/g, "-").toLowerCase()}`;
  return (
    <Card role="group" aria-labelledby={id} className="gap-0 rounded-xl py-5 shadow-xs">
      <CardContent className="grid gap-2 px-5">
        <p id={id} className="text-[0.8125rem] font-medium text-muted-foreground">
          {label}
        </p>
        <p className="text-3xl leading-none font-semibold tracking-tight tabular-nums">
          {value === null || value === "failed" ? (
            <>
              <span aria-hidden="true" className="text-muted-foreground/50">
                –
              </span>
              <span className="sr-only">{value === null ? copy.overview.loadingValue : copy.overview.notLoaded}</span>
            </>
          ) : (
            value
          )}
        </p>
        <p className="text-xs text-muted-foreground">{hint}</p>
      </CardContent>
    </Card>
  );
}

function ListCard({ title, id, footer, children }: { title: string; id: string; footer?: ReactNode; children: ReactNode }) {
  return (
    <Card role="region" aria-labelledby={id} className="gap-0 overflow-hidden rounded-xl py-0 shadow-xs">
      <CardHeader className="border-b px-5 py-4 [.border-b]:pb-4">
        <CardTitle id={id} className="text-base">
          {title}
        </CardTitle>
      </CardHeader>
      <CardContent className="px-0">{children}</CardContent>
      {footer}
    </Card>
  );
}

function PermitRow({ site, p, title, children }: { site: string; p: PermitView; title: string; children?: ReactNode }) {
  return (
    <li className="border-b last:border-b-0">
      <Link
        to={paths.permit(site, p.id)}
        className="group flex items-center gap-3 px-5 py-3.5 text-foreground no-underline outline-none hover:bg-muted/60 focus-visible:bg-accent focus-visible:ring-[3px] focus-visible:ring-ring focus-visible:ring-inset"
      >
        <span className="shrink-0 rounded-md border bg-muted px-2 py-0.5 font-mono text-xs font-semibold">{p.id}</span>
        <span className="grid min-w-0 flex-1 gap-0.5">
          <span className="truncate text-sm font-medium">{title}</span>
          <span className="text-xs text-muted-foreground">{stateName(p.state)}</span>
        </span>
        <ChevronRightIcon aria-hidden="true" className="size-4 shrink-0 text-muted-foreground group-hover:text-foreground" />
      </Link>
      {children}
    </li>
  );
}

function Empty({ children }: { children: ReactNode }) {
  return <p className="px-5 py-8 text-center text-sm text-muted-foreground">{children}</p>;
}

export function Overview() {
  const { site = "" } = useParams();
  const permits = usePermits(site);
  const areas = useAreas(site);
  const title = usePermitTitle(site);
  const siteName = useSiteName(site);
  const current = useShownCurrent(keys.permits(site));

  const all = permits.data;
  const open = all?.filter((p) => !ENDED_STATES.has(p.state));
  const waiting = all?.filter(isWaitingOnCaller);
  const overrides = all?.filter(overrideInEffect);
  // A failed load (no data to show) is said so, never left as "Loading".
  const permitsFailed = permits.isError && all === undefined;
  const areasFailed = areas.isError && areas.data === undefined;
  const count = (list: readonly unknown[] | undefined): StatValue =>
    list !== undefined ? list.length : permitsFailed ? "failed" : null;
  const closedAreas = useMemo((): StatValue => {
    if (areas.data === undefined) return null;
    const now = Date.now();
    return areas.data.filter((a) => closedNow(a, now)).length;
  }, [areas.data]);

  return (
    <section className="grid gap-6 md:gap-8" aria-labelledby="overview-title">
      <PageHeader
        titleId="overview-title"
        eyebrow={siteName}
        title={copy.overview.title}
        subtitle={copy.overview.subtitle}
        actions={
          <>
            <Button asChild variant="outline">
              <Link to={paths.check(site)}>
                <MapPinIcon aria-hidden="true" />
                {copy.shell.check}
              </Link>
            </Button>
            <Button asChild className="shadow-md shadow-primary/25">
              <Link to={paths.map(site)}>
                <MapIcon aria-hidden="true" />
                {copy.overview.openMap}
              </Link>
            </Button>
          </>
        }
      />

      {permitsFailed && (
        <ErrorNotice message={userMessage(permits.error)} onRetry={() => void permits.refetch()} />
      )}
      {areasFailed && <ErrorNotice message={userMessage(areas.error)} onRetry={() => void areas.refetch()} />}

      <div aria-label={copy.overview.stats} role="group" className="grid grid-cols-2 gap-3 md:gap-4 lg:grid-cols-4">
        <Stat
          label={copy.overview.openPermits}
          value={count(open)}
          hint={all === undefined ? "" : copy.overview.openPermitsHint(all.length)}
        />
        <Stat label={copy.overview.waitingOnYou} value={count(waiting)} hint={copy.overview.waitingHint} />
        <Stat label={copy.overview.activeOverrides} value={count(overrides)} hint={copy.overview.overridesHint} />
        <Stat label={copy.overview.closedAreas} value={areasFailed ? "failed" : closedAreas} hint={copy.overview.areasHint} />
      </div>

      <div className="grid items-start gap-4 md:gap-6 lg:grid-cols-[minmax(0,3fr)_minmax(0,2fr)]">
        <ListCard
          title={copy.overview.waitingOnYou}
          id="overview-waiting"
          footer={
            <div className="border-t px-5 py-3">
              <Link
                to={paths.permits(site)}
                className="inline-flex items-center gap-1 text-sm font-medium text-primary underline-offset-4 hover:underline"
              >
                {copy.overview.viewAll}
                <ChevronRightIcon aria-hidden="true" className="size-4" />
              </Link>
            </div>
          }
        >
          {waiting === undefined ? (
            <Empty>{permitsFailed ? copy.overview.notLoaded : copy.permits.loading}</Empty>
          ) : waiting.length === 0 ? (
            <Empty>{copy.overview.waitingNone}</Empty>
          ) : (
            <ul>
              {waiting.map((p) => (
                <PermitRow key={p.id} site={site} p={p} title={title(p)} />
              ))}
            </ul>
          )}
        </ListCard>

        <ListCard title={copy.overview.activeOverrides} id="overview-overrides">
          {overrides === undefined ? (
            <Empty>{permitsFailed ? copy.overview.notLoaded : copy.permits.loading}</Empty>
          ) : overrides.length === 0 ? (
            <Empty>{copy.overview.overridesNone}</Empty>
          ) : (
            <ul>
              {overrides.map((p) => (
                <PermitRow key={p.id} site={site} p={p} title={title(p)}>
                  {p.override != null && (
                    <div className="px-5 pb-3.5 text-sm">
                      <Countdown expiresAt={p.override.expires_at} current={current} />
                    </div>
                  )}
                </PermitRow>
              ))}
            </ul>
          )}
        </ListCard>
      </div>
    </section>
  );
}
