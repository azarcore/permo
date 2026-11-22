// A permit's history, read from the site log (`GET /events`) and filtered
// here by permit id. Display only: the permit's state always comes from the
// server's permit view, never from replaying these events. Pages already
// read are kept, so a refetch (each live event invalidates it) only reads
// the events recorded since.

import { useQuery, useQueryClient } from "@tanstack/react-query";

import { api, apiPath, userMessage } from "../api/client";
import type { EventBody } from "../api/events";
import { keys } from "../api/keys";
import { copy } from "../copy";
import { explain } from "../outcome/explain";
import { outcomeOf } from "../outcome/Outcome";
import { ActorName } from "../people/ActorName";
import { when } from "./format";

/** One row of `GET /events`. */
interface EventRow {
  seq: number;
  kind: string;
  recorded_at: string;
  event: EventBody;
}

interface HistoryData {
  /** Next seq to read from. */
  next: number;
  rows: EventRow[];
}

/** The server's largest page. */
const PAGE = 500;

/** Whether an event concerns `permit` (its own events, clock changes, re-checks). */
function concerns(e: EventBody, permit: string): boolean {
  if ("permit" in e && e.permit === permit) return true;
  if (e.kind === "ticked" && e.changed.includes(permit)) return true;
  return "rechecks" in e && e.rechecks.some((r) => r.activity === permit);
}

async function readSince(site: string, permit: string, from: HistoryData, signal: AbortSignal) {
  let next = from.next;
  const rows = [...from.rows];
  for (;;) {
    const page = await api.get<EventRow[]>(
      `${apiPath`/api/sites/${site}/events`}?from=${next}&limit=${PAGE}`,
      { signal },
    );
    for (const row of page) {
      if (concerns(row.event, permit)) rows.push(row);
      next = Math.max(next, row.seq + 1);
    }
    if (page.length < PAGE) return { next, rows };
  }
}

/** What happened, in words (not the outcome). */
function What({ e, permit }: { e: EventBody; permit: string }) {
  switch (e.kind) {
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
            <span className="muted">
              {" "}
              {copy.history.reason} {e.transition.reason}
            </span>
          )}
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

export function History({ site, permit }: { site: string; permit: string }) {
  const queryClient = useQueryClient();
  const key = keys.permitHistory(site, permit);
  const history = useQuery({
    queryKey: key,
    queryFn: ({ signal }) => {
      const have = queryClient.getQueryData<HistoryData>(key) ?? { next: 0, rows: [] };
      return readSince(site, permit, have, signal);
    },
  });
  const headingId = `history-${permit}`;
  const rows = history.data?.rows ?? [];

  return (
    <section className="permit__section" aria-labelledby={headingId}>
      <h2 id={headingId}>{copy.permits.history}</h2>
      <p className="muted small">{copy.permits.historyNote}</p>
      {history.isPending && <p className="muted">{copy.permits.historyLoading}</p>}
      {history.isError && (
        <div className="notice notice--error" role="alert">
          <span className="notice__icon" aria-hidden="true">
            !
          </span>
          <div>
            <p>{userMessage(history.error)}</p>
            <button type="button" className="button" onClick={() => void history.refetch()}>
              {copy.errors.retry}
            </button>
          </div>
        </div>
      )}
      {history.isSuccess && rows.length === 0 && <p className="muted">{copy.permits.historyEmpty}</p>}
      {rows.length > 0 && (
        <ol className="history">
          {[...rows].reverse().map((row) => {
            const e = row.event;
            const own = "permit" in e && e.permit === permit;
            const by = "by" in e ? e.by : undefined;
            const outcome = own ? explain(outcomeOf(e)).title : undefined;
            return (
              <li key={row.seq} className="history__item">
                <p className="history__what">
                  <What e={e} permit={permit} />
                </p>
                <p className="muted small">
                  <time dateTime={row.recorded_at}>{when(row.recorded_at)}</time>
                  {by !== undefined && own && (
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
    </section>
  );
}
