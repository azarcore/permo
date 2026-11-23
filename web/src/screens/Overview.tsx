// The site home, "Soft product" (spec §2b item 4): a hero band with the
// date, a headline built from the permits waiting on the caller, a one-line
// summary of the map for one work type right now and the mini-map; four
// number tiles (open permits, waiting on you, active overrides, closed
// areas); then the permits waiting on the caller, the overrides in effect
// and the latest changes on site. Counts are of what the server sent, never
// verdicts, and nothing is counted before its data has loaded. The map
// summary counts the server's verdicts only while they are current, and the
// headline counts waiting permits only while the permits are.

import { ChevronRightIcon, MapIcon } from "lucide-react";
import { useMemo, type ReactNode } from "react";
import { Link, useParams } from "react-router";

import { Button } from "@/components/ui/button";
import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card";
import { cn } from "@/lib/utils";

import { userMessage } from "../api/client";
import { keys } from "../api/keys";
import { useAreas, useMembers, usePermits, useSiteName, type AreaView, type PermitView } from "../api/queries";
import { ErrorNotice } from "../app/Notice";
import { DARK_BUTTON, IdPill } from "../app/soft";
import { paths } from "../app/paths";
import { copy, stateName } from "../copy";
import { useShownCurrent } from "../live/LiveProvider";
import { MiniMap, useMapNow } from "../map/MiniMap";
import { Countdown } from "../override/Countdown";
import { actorLabel } from "../people/ActorName";
import { whenShort } from "../permits/format";
import { ENDED_STATES, isWaitingOnCaller } from "../permits/lifecycle";
import { usePermitTitle } from "../permits/usePermitTitle";
import { heroDate, mapSummary, overviewHeadline } from "./overviewText";
import { SiteActivity } from "./SiteActivity";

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

/** A number tile; `hot` fills it blue (the one that asks something of the caller). */
function Stat({ label, value, hint, hot = false }: { label: string; value: StatValue; hint: string; hot?: boolean }) {
  const id = `stat-${label.replace(/\W+/g, "-").toLowerCase()}`;
  return (
    <div
      role="group"
      aria-labelledby={id}
      className={cn(
        "grid content-start gap-1 rounded-2xl px-4 py-4 md:px-[1.125rem]",
        hot ? "bg-primary text-primary-foreground" : "bg-tile",
      )}
    >
      <p id={id} className={cn("text-[0.8125rem] font-semibold", !hot && "text-muted-foreground")}>
        {label}
      </p>
      <p className="text-[2.125rem] leading-tight font-extrabold tracking-[-0.02em] tabular-nums">
        {value === null || value === "failed" ? (
          <>
            <span aria-hidden="true" className="opacity-50">
              –
            </span>
            <span className="sr-only">{value === null ? copy.overview.loadingValue : copy.overview.notLoaded}</span>
          </>
        ) : (
          value
        )}
      </p>
      <p className={cn("text-xs", !hot && "text-muted-foreground")}>{hint}</p>
    </div>
  );
}

function ListCard({
  title,
  id,
  action,
  children,
}: {
  title: string;
  id: string;
  action?: ReactNode;
  children: ReactNode;
}) {
  return (
    <Card role="region" aria-labelledby={id} className="gap-0 overflow-hidden rounded-2xl border-hairline py-0 shadow-none">
      <CardHeader className="flex flex-row items-center gap-3 px-5 pt-[1.125rem] pb-1">
        <CardTitle id={id} className="text-[0.9375rem] font-extrabold">
          {title}
        </CardTitle>
        {action !== undefined && <div className="ml-auto">{action}</div>}
      </CardHeader>
      <CardContent className="px-0 pb-2">{children}</CardContent>
    </Card>
  );
}

/** An override row: the whole row opens the permit. */
function PermitRow({ site, p, title, children }: { site: string; p: PermitView; title: string; children?: ReactNode }) {
  return (
    <li className="border-t border-hairline first:border-t-0">
      <Link
        to={paths.permit(site, p.id)}
        className="group flex items-center gap-3 px-5 py-3 text-foreground no-underline outline-none hover:bg-tile focus-visible:bg-accent focus-visible:ring-[3px] focus-visible:ring-ring focus-visible:ring-inset"
      >
        <IdPill id={p.id} className="py-1.5" />
        <span className="grid min-w-0 flex-1 gap-0.5">
          <span className="truncate text-sm font-bold">{title}</span>
          <span className="text-xs text-muted-foreground">{stateName(p.state)}</span>
        </span>
        <ChevronRightIcon aria-hidden="true" className="size-4 shrink-0 text-muted-foreground group-hover:text-foreground" />
      </Link>
      {children}
    </li>
  );
}

/** "Today 10:00 – Today 14:00"; an open-ended window shows its start only. */
function windowText(w: PermitView["window"]): string {
  return w.end == null ? whenShort(w.start) : `${whenShort(w.start)} – ${whenShort(w.end)}`;
}

/** A permit waiting on the caller: id, title, requester and window, and "Review" (signing happens on the permit). */
function WaitingRow({ site, p, title, holder }: { site: string; p: PermitView; title: string; holder: string | null }) {
  return (
    <li className="flex items-center gap-3 border-t border-hairline px-5 py-3 first:border-t-0">
      <IdPill id={p.id} className="py-1.5" />
      <div className="grid min-w-0 flex-1 gap-0.5">
        <p className="truncate text-sm font-bold">{title}</p>
        <p className="text-xs text-muted-foreground">
          {holder !== null && `${copy.overview.requestedBy(holder)} · `}
          {windowText(p.window)}
        </p>
      </div>
      <Link
        to={paths.permit(site, p.id)}
        aria-label={copy.overview.reviewPermit(p.id)}
        className={DARK_BUTTON}
      >
        {copy.overview.review}
      </Link>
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
  const members = useMembers(site);
  const title = usePermitTitle(site);
  const siteName = useSiteName(site);
  const current = useShownCurrent(keys.permits(site));
  const map = useMapNow(site);
  const today = useMemo(() => heroDate(new Date()), []);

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

  // A count is claimed only while the permits are current; otherwise a
  // neutral line (the loading line until they first arrive).
  const headline = permitsFailed
    ? copy.overview.headlineFailed
    : waiting !== undefined && !current
      ? copy.overview.headlineNotCurrent
      : overviewHeadline(waiting?.length ?? null);
  const summary = mapSummary(map.workType?.name ?? "", map.verdicts, map.roomIds, map.current && map.workType !== undefined);
  // Names wait for the member list (a failed one names everyone "Someone").
  const holder = (id: string) => (members.isPending ? null : actorLabel(members.data, id));

  return (
    <section className="grid gap-5 md:gap-6" aria-labelledby="overview-title">
      <h1 id="overview-title" className="sr-only">
        {copy.overview.title}
      </h1>

      <div className="grid items-center gap-5 rounded-[20px] bg-(image:--hero-gradient) p-5 md:px-[1.625rem] md:py-6 lg:grid-cols-[minmax(0,1fr)_minmax(0,22.5rem)]">
        <div className="min-w-0">
          <p className="text-sm font-semibold text-muted-foreground">
            {siteName !== "" && (
              <>
                <span>{siteName}</span> ·{" "}
              </>
            )}
            {today}
          </p>
          <p className="mt-1.5 text-[1.625rem] leading-[1.15] font-extrabold tracking-[-0.02em] text-balance md:text-[2rem]">
            {headline}
          </p>
          <p className="mt-2.5 max-w-[44ch] text-[0.9375rem] font-medium text-muted-foreground">{summary}</p>
          <div className="mt-[1.125rem] flex flex-wrap gap-2.5">
            {/* 44 px on a phone, 40 px from md up. */}
            <Button asChild size="lg" className="h-11 px-4 font-bold md:h-10">
              <Link to={paths.permits(site)}>{copy.overview.reviewPermits}</Link>
            </Button>
            <Button asChild size="lg" variant="secondary" className="h-11 border-transparent px-4 font-bold md:h-10">
              <Link to={paths.map(site)}>
                <MapIcon aria-hidden="true" />
                {copy.overview.openMap}
              </Link>
            </Button>
          </div>
        </div>
        <MiniMap site={site} />
      </div>

      {permitsFailed && (
        <ErrorNotice message={userMessage(permits.error)} onRetry={() => void permits.refetch()} />
      )}
      {areasFailed && <ErrorNotice message={userMessage(areas.error)} onRetry={() => void areas.refetch()} />}

      <div aria-label={copy.overview.stats} role="group" className="grid grid-cols-2 gap-3 md:gap-3.5 lg:grid-cols-4">
        <Stat
          label={copy.overview.openPermits}
          value={count(open)}
          hint={all === undefined ? "" : copy.overview.openPermitsHint(all.length)}
        />
        <Stat label={copy.overview.waitingOnYou} value={count(waiting)} hint={copy.overview.waitingHint} hot />
        <Stat label={copy.overview.activeOverrides} value={count(overrides)} hint={copy.overview.overridesHint} />
        <Stat label={copy.overview.closedAreas} value={areasFailed ? "failed" : closedAreas} hint={copy.overview.areasHint} />
      </div>

      <div className="grid items-start gap-4 lg:grid-cols-[minmax(0,1.3fr)_minmax(0,1fr)]">
        <div className="grid gap-4">
          <ListCard
            title={copy.overview.waitingOnYou}
            id="overview-waiting"
            action={
              <Link
                to={paths.permits(site)}
                // 44 px tall on a phone.
                className="inline-flex min-h-11 items-center gap-0.5 rounded-xl text-xs font-bold md:min-h-0 text-primary underline-offset-4 outline-none hover:underline focus-visible:ring-[3px] focus-visible:ring-ring"
              >
                {copy.overview.viewAll}
                <ChevronRightIcon aria-hidden="true" className="size-3.5" />
              </Link>
            }
          >
            {waiting === undefined ? (
              <Empty>{permitsFailed ? copy.overview.notLoaded : copy.permits.loading}</Empty>
            ) : waiting.length === 0 ? (
              <Empty>{copy.overview.waitingNone}</Empty>
            ) : (
              <ul>
                {waiting.map((p) => (
                  <WaitingRow key={p.id} site={site} p={p} title={title(p)} holder={holder(p.holder)} />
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
                      <div className="px-5 pb-3 text-sm">
                        <Countdown expiresAt={p.override.expires_at} current={current} />
                      </div>
                    )}
                  </PermitRow>
                ))}
              </ul>
            )}
          </ListCard>
        </div>

        <ListCard title={copy.overview.today} id="overview-today">
          <SiteActivity site={site} />
        </ListCard>
      </div>
    </section>
  );
}
