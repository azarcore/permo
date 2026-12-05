// A permit's history, read from the site log (`GET /events`) and filtered
// here by permit id. Display only: the permit's state always comes from the
// server's permit view, never from replaying these events.
//
// Bounded: the first read starts WINDOW events before the site's head seq
// (from `GET /api/sites/{site}`); "Show older events" reads the window
// before that. Progress is merged into the query data after every page, so
// a read interrupted by a live invalidation resumes where it stopped, and a
// refresh reads only events after the highest seq already read.

import { useQuery, useQueryClient } from "@tanstack/react-query";
import { useState } from "react";

import { Button } from "@/components/ui/button";
import { cn } from "@/lib/utils";

import { api, apiPath, userMessage } from "../api/client";
import type { EventBody } from "../api/events";
import { keys } from "../api/keys";
import { useModel } from "../api/queries";
import { useSite } from "../api/sites";
import { ErrorNotice } from "../app/Notice";
import { copy } from "../copy";
import { explain } from "../outcome/explain";
import { outcomeOf } from "../outcome/Outcome";
import { ActorName } from "../people/ActorName";
import { whenShort } from "./format";
import { SectionCard } from "./section";

/** One row of `GET /events`. */
interface EventRow {
  seq: number;
  kind: string;
  recorded_at: string;
  event: EventBody;
}

export interface HistoryData {
  /** Lowest seq covered: every event from here up to `next` has been read. */
  oldest: number;
  /** Next seq to read forward from. */
  next: number;
  /** This permit's events, by seq. */
  rows: EventRow[];
}

/** The server's largest page. */
const PAGE = 500;
/** Events read on first open, and per "Show older events". */
export const HISTORY_WINDOW = 2000;

/**
 * Whether an event concerns `permit` (its own events, clock changes,
 * re-checks, a lost isolation it joined, a gas event that changed it).
 */
function concerns(e: EventBody, permit: string): boolean {
  if ("permit" in e && e.permit === permit) return true;
  if (e.kind === "ticked" && e.changed.includes(permit)) return true;
  // A gas event may suspend a permit that lost its gas evidence (its effects name it).
  if ((e.kind === "gas_test_recorded" || e.kind === "gas_reported") && e.effects?.permits?.some((p) => p.id === permit) === true) {
    return true;
  }
  if (e.kind === "isolation_lost") {
    const fx = e.effects ?? null;
    if (fx?.certificates?.some((c) => c.id === e.certificate && c.joined.includes(permit)) === true) return true;
    if (fx?.permits?.some((p) => p.id === permit) === true) return true;
  }
  return "rechecks" in e && e.rechecks.some((r) => r.activity === permit);
}

/** Two reads of the log joined (each covers a contiguous seq range touching the other). */
function merge(a: HistoryData | undefined, b: HistoryData): HistoryData {
  if (a === undefined) return b;
  const bySeq = new Map<number, EventRow>();
  for (const r of a.rows) bySeq.set(r.seq, r);
  for (const r of b.rows) bySeq.set(r.seq, r);
  return {
    oldest: Math.min(a.oldest, b.oldest),
    next: Math.max(a.next, b.next),
    rows: [...bySeq.values()].sort((x, y) => x.seq - y.seq),
  };
}

function eventsPage(site: string, from: number, limit: number, signal?: AbortSignal) {
  return api.get<EventRow[]>(`${apiPath`/api/sites/${site}/events`}?from=${from}&limit=${limit}`, {
    signal,
  });
}

/**
 * This permit's events read from the site log (one cache entry per permit;
 * the History card and the step bar both observe it).
 */
export function usePermitHistory(site: string, permit: string) {
  const queryClient = useQueryClient();
  const siteQuery = useSite(site);
  const headSeq = siteQuery.data?.seq;
  const key = keys.permitHistory(site, permit);

  /** Merges progress into the cached history (unless this read was cancelled). */
  const save = (progress: HistoryData, signal?: AbortSignal) => {
    if (signal?.aborted === true) return;
    queryClient.setQueryData<HistoryData>(key, (prev) => merge(prev, progress));
  };

  const history = useQuery({
    queryKey: key,
    enabled: headSeq !== undefined,
    queryFn: async ({ signal }) => {
      const have = queryClient.getQueryData<HistoryData>(key);
      const start = Math.max(0, (headSeq ?? 0) - HISTORY_WINDOW);
      let progress: HistoryData = have ?? { oldest: start, next: start, rows: [] };
      for (;;) {
        const page = await eventsPage(site, progress.next, PAGE, signal);
        let next = progress.next;
        const rows = [...progress.rows];
        for (const row of page) {
          if (concerns(row.event, permit)) rows.push(row);
          next = Math.max(next, row.seq + 1);
        }
        progress = { oldest: progress.oldest, next, rows };
        if (page.length < PAGE) break;
        save(progress, signal);
      }
      return merge(queryClient.getQueryData<HistoryData>(key), progress);
    },
  });
  return { history, siteQuery, key, save };
}

export function History({ site, permit }: { site: string; permit: string }) {
  const queryClient = useQueryClient();
  const { history, siteQuery, key, save } = usePermitHistory(site, permit);
  // Space names for gas events (the model is cached); the id until it loads.
  const model = useModel(site);
  const spaceName = (id: string) => model.data?.spaces.find((x) => x.id === id)?.name ?? id;
  const [older, setOlder] = useState<{ loading: boolean; error: unknown }>({ loading: false, error: null });

  async function showOlder() {
    const data = queryClient.getQueryData<HistoryData>(key);
    if (data === undefined || data.oldest === 0 || older.loading) return;
    const end = data.oldest;
    const from = Math.max(0, end - HISTORY_WINDOW);
    setOlder({ loading: true, error: null });
    try {
      let cursor = from;
      const rows: EventRow[] = [];
      while (cursor < end) {
        const limit = Math.min(PAGE, end - cursor);
        const page = await eventsPage(site, cursor, limit);
        for (const row of page) {
          if (row.seq < end && concerns(row.event, permit)) rows.push(row);
          cursor = Math.max(cursor, row.seq + 1);
        }
        if (page.length < limit) break;
        // Pages read so far are kept even if a later one fails.
        save({ oldest: data.oldest, next: data.next, rows });
      }
      save({ oldest: from, next: data.next, rows });
      setOlder({ loading: false, error: null });
    } catch (e) {
      setOlder({ loading: false, error: e });
    }
  }

  const headingId = `history-${permit}`;
  const data = history.data;
  const rows = data?.rows ?? [];
  const partial = data !== undefined && data.oldest > 0;
  const loading = !siteQuery.isError && (siteQuery.isPending || history.isPending);

  return (
    <SectionCard title={copy.permits.history} id={headingId}>
      <p className="-mt-1 text-xs text-muted-foreground">{copy.permits.historyNote}</p>
      {loading && <p className="text-sm text-muted-foreground">{copy.permits.historyLoading}</p>}
      {siteQuery.isError && (
        <ErrorNotice message={userMessage(siteQuery.error)} onRetry={() => void siteQuery.refetch()} />
      )}
      {history.isError && (
        <ErrorNotice message={userMessage(history.error)} onRetry={() => void history.refetch()} />
      )}
      {data !== undefined && rows.length === 0 && !history.isFetching && (
        <p className="text-sm text-muted-foreground">
          {partial ? copy.permits.historyEmptyRecent : copy.permits.historyEmpty}
        </p>
      )}
      {rows.length > 0 && (
        // A timeline, newest first: a dot per event on one line.
        <ol className="ml-1.5 grid border-l-2 border-hairline pl-5">
          {[...rows].reverse().map((row, i) => {
            const e = row.event;
            const own = "permit" in e && e.permit === permit;
            const by = "by" in e ? e.by : undefined;
            const outcome = own ? explain(outcomeOf(e)).title : undefined;
            return (
              <li key={row.seq} className="relative grid gap-0.5 py-2">
                <span
                  aria-hidden="true"
                  className={cn(
                    "absolute top-3.5 -left-[calc(1.5625rem+1px)] size-2.5 rounded-full border-2",
                    i === 0 ? "border-primary bg-primary" : "border-muted-foreground/60 bg-card",
                  )}
                />
                <p className="history__what text-sm font-bold">
                  <What e={e} permit={permit} spaceName={spaceName} />
                </p>
                <p className="text-xs text-muted-foreground">
                  <time dateTime={row.recorded_at}>{whenShort(row.recorded_at)}</time>
                  {by !== undefined && (own || BY_SHOWN.has(e.kind)) && (
                    <>
                      {" "}
                      {copy.permits.historyBy} <ActorName id={by} />
                    </>
                  )}
                  {outcome !== undefined && <> · {outcome}</>}
                </p>
              </li>
            );
          })}
        </ol>
      )}
      {partial && (
        <div className="grid justify-items-start gap-2">
          {rows.length > 0 && <p className="text-xs text-muted-foreground">{copy.permits.historyRecentNote}</p>}
          {older.error !== null && (
            <ErrorNotice message={userMessage(older.error)} onRetry={() => void showOlder()} />
          )}
          <Button variant="outline" size="sm" disabled={older.loading} onClick={() => void showOlder()}>
            {older.loading ? copy.permits.loadingOlder : copy.permits.showOlder}
          </Button>
        </div>
      )}
    </SectionCard>
  );
}

/** Events of others that a permit's history names the actor of. */
const BY_SHOWN = new Set(["isolation_lost", "gas_test_recorded", "gas_reported"]);

/** What happened, in words (not the outcome). */
function What({ e, permit, spaceName }: { e: EventBody; permit: string; spaceName: (id: string) => string }) {
  switch (e.kind) {
    case "gas_test_recorded": {
      const outcome = e.effects?.gas_tests?.find((t) => t.id === e.test)?.outcome.name;
      const result = outcome === undefined ? null : (copy.history.gasResult[outcome] ?? outcome);
      return <>{copy.history.gasTest(e.test, spaceName(e.space), result)}</>;
    }
    case "gas_reported":
      return <>{copy.history.gasReported(e.report, spaceName(e.space))}</>;
    case "permit_created":
      if (e.permit === permit) return <>{copy.history.created}</>;
      break;
    case "permit_transitioned":
      if (e.permit !== permit) break;
      return (
        <>
          {copy.history.transition(e.transition.name)}
          {e.transition.name === "handover" && (
            <>
              {" "}
              {copy.history.handoverTo} <ActorName id={e.transition.to} />
            </>
          )}
          {e.transition.name === "suspend" && (
            <span className="text-muted-foreground">
              {" "}
              {copy.history.reason} {e.transition.reason}
            </span>
          )}
          {(e.left?.length ?? 0) > 0 && (
            <span className="text-muted-foreground"> · {copy.history.leftOnClose((e.left ?? []).join(", "))}</span>
          )}
        </>
      );
    case "isolation_joined":
      if (e.permit === permit) return <>{copy.history.joined(e.certificate)}</>;
      break;
    case "isolation_left":
      if (e.permit === permit) return <>{copy.history.left(e.certificate)}</>;
      break;
    case "isolation_lost":
      return (
        <>
          {copy.history.lost(e.certificate)}
          <span className="text-muted-foreground">
            {" "}
            {copy.history.reason} {e.reason}
          </span>
        </>
      );
    case "control_confirmed":
      if (e.permit === permit) return <>{copy.history.control(e.control)}</>;
      break;
    case "permit_overridden":
      if (e.permit === permit) return <>{copy.history.overridden(e.category, e.duration_minutes)}</>;
      break;
    case "ticked":
      if (e.changed.includes(permit)) return <>{copy.history.ticked}</>;
      break;
  }
  return <>{copy.history.recheck(e.kind)}</>;
}
