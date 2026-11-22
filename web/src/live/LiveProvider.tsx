// One live stream per open site. Events never change state here: they
// invalidate the matching queries and the screens re-fetch the server's
// views. `current` says whether what the screens show may be called current;
// when it is false every verdict renders grey "not current" (SR-WEB-001).

import { useQueryClient, type QueryClient } from "@tanstack/react-query";
import {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useMemo,
  useRef,
  useState,
  useSyncExternalStore,
  type ReactNode,
} from "react";
import { useNavigate } from "react-router";

import { useAuth } from "../api/auth";
import { ApiError, reportUnauthorized } from "../api/client";
import { forSite, keys } from "../api/keys";
import { paths } from "../app/paths";
import { openSiteStream } from "./stream";

export type LiveStatus = "live" | "connecting" | "stale" | "unavailable" | "revoked";

export interface Live {
  status: LiveStatus;
  /** Seq of the last event received (null before the first). */
  lastSeq: number | null;
  /** Live, a frame within the last 20 s, and every shown query re-fetched since connecting. */
  current: boolean;
  /**
   * Highest seq after which the site may have changed: of the last event
   * other than `check_recorded`, or a control frame's `last_seq` (events up
   * to it may have been skipped). Null before any. An answer recorded at
   * seq N is no longer known to be current once this exceeds N.
   */
  lastChangeSeq: number | null;
  /**
   * Bumped whenever the stream position is unknown: the log was reset (seqs
   * start over), or a connection opened without `from` (the server starts
   * at its head; events recorded before it are never delivered). Answers
   * recorded under an older epoch can't be known to be current.
   */
  logEpoch: number;
  /** Bumped on every connection open. */
  openCount: number;
  /**
   * A frame (event, control or keep-alive) has arrived since the last open,
   * so the replay of missed events has begun.
   */
  heardSinceOpen: boolean;
}

/** No frame for this long (keep-alives come every 15 s): not current. */
export const STALE_AFTER_MS = 20_000;
/** No frame for this long: the connection is dropped and reopened. */
export const STALL_RECONNECT_MS = 30_000;
/** A stream up this long counts as healthy: the backoff starts over. */
export const HEALTHY_AFTER_MS = 10_000;
const BACKOFF_MIN_MS = 1_000;
const BACKOFF_MAX_MS = 30_000;
/** Each delay is spread ±20 % so many clients do not reconnect in step. */
const JITTER = 0.2;

/** Location state for the site picker after leaving a site. */
export interface LeftSiteState {
  notice: "noAccess";
}

const LiveContext = createContext<Live | null>(null);

/** Delay before reconnect attempt `attempt` (0-based); `random` in [0, 1). */
export function backoffDelay(attempt: number, random: () => number): number {
  const base = Math.min(BACKOFF_MIN_MS * 2 ** attempt, BACKOFF_MAX_MS);
  const factor = 1 - JITTER + 2 * JITTER * random();
  return Math.round(Math.min(base * factor, BACKOFF_MAX_MS));
}

function sleep(ms: number, signal: AbortSignal): Promise<void> {
  return new Promise((resolve) => {
    const timer = setTimeout(done, ms);
    signal.addEventListener("abort", done, { once: true });
    function done() {
      clearTimeout(timer);
      signal.removeEventListener("abort", done);
      resolve();
    }
  });
}

function lastSeqOf(data: unknown): number | null {
  if (typeof data !== "object" || data === null) return null;
  const seq = (data as Record<string, unknown>).last_seq;
  return typeof seq === "number" && Number.isSafeInteger(seq) && seq >= 0 ? seq : null;
}

/** The query keys an event of `kind` can change; "all" = every site query. */
function affectedBy(site: string, kind: string): (readonly unknown[])[] | "all" {
  if (kind === "check_recorded" || kind === "site_created") return [];
  if (kind.startsWith("permit_") || kind === "control_confirmed" || kind === "ticked") {
    return [keys.permits(site), keys.verdictMap(site), keys.overrides(site)];
  }
  // Re-checks in an area event can suspend permits.
  if (kind.startsWith("area_")) return [keys.areas(site), keys.verdictMap(site), keys.permits(site)];
  // role_*, packs_activated, and any kind this client does not know.
  return "all";
}

/**
 * Collects the keys hit by the events of one chunk and invalidates each once
 * after the chunk, so a burst (a replay) does not refetch per event. The
 * default `cancelRefetch` stays: a response that predates an event is dropped.
 */
function invalidator(client: QueryClient, site: string) {
  let all = false;
  const pending = new Map<string, readonly unknown[]>();
  let scheduled = false;
  const flush = () => {
    scheduled = false;
    if (all) void client.invalidateQueries({ predicate: forSite(site) });
    else for (const queryKey of pending.values()) void client.invalidateQueries({ queryKey });
    all = false;
    pending.clear();
  };
  return (kind: string) => {
    const hit = affectedBy(site, kind);
    if (hit === "all") all = true;
    else for (const key of hit) pending.set(JSON.stringify(key), key);
    if (!scheduled && (all || pending.size > 0)) {
      scheduled = true;
      queueMicrotask(flush);
    }
  };
}

/**
 * True when no shown query of the site holds data older than the current
 * connection (so the reload after (re)connecting has finished).
 */
function useFreshSince(client: QueryClient, site: string, connectedAt: number | null): boolean {
  const cache = client.getQueryCache();
  const subscribe = useCallback((onChange: () => void) => cache.subscribe(onChange), [cache]);
  const snapshot = () => {
    if (connectedAt === null) return false;
    return cache.findAll({ predicate: forSite(site) }).every((q) => {
      if (!q.isActive() || q.state.data === undefined) return true;
      const at = q.state.dataUpdatedAt;
      return at > connectedAt || (at === connectedAt && !q.state.isInvalidated);
    });
  };
  return useSyncExternalStore(subscribe, snapshot, snapshot);
}

type Link = "connecting" | "live" | "unavailable" | "revoked";

export function LiveProvider({
  site,
  children,
  random = Math.random,
}: {
  site: string;
  children: ReactNode;
  /** Source of the backoff jitter (tests pass a fixed one). */
  random?: () => number;
}) {
  const { token } = useAuth();
  const client = useQueryClient();
  const navigate = useNavigate();
  const navigateRef = useRef(navigate);
  useEffect(() => {
    navigateRef.current = navigate;
  }, [navigate]);

  const [link, setLink] = useState<Link>("connecting");
  const [stale, setStale] = useState(false);
  const [lastSeq, setLastSeq] = useState<number | null>(null);
  const [lastChangeSeq, setLastChangeSeq] = useState<number | null>(null);
  const [logEpoch, setLogEpoch] = useState(0);
  const [openCount, setOpenCount] = useState(0);
  const [heardSinceOpen, setHeardSinceOpen] = useState(false);
  const [connectedAt, setConnectedAt] = useState<number | null>(null);
  const fresh = useFreshSince(client, site, connectedAt);

  useEffect(() => {
    if (token === null) return;
    const stop = new AbortController();
    let seq: number | null = null;
    const invalidate = invalidator(client, site);
    const changedAt = (at: number) =>
      setLastChangeSeq((prev) => (prev === null || at > prev ? at : prev));

    const leave = () => {
      setLink("revoked");
      const state: LeftSiteState = { notice: "noAccess" };
      navigateRef.current(paths.sites, { replace: true, state });
      client.removeQueries({ predicate: forSite(site) });
      void client.invalidateQueries({ queryKey: keys.sites() });
    };

    const run = async () => {
      let attempt = 0;
      let down: "connecting" | "unavailable" = "connecting";
      while (!stop.signal.aborted) {
        const conn = new AbortController();
        const abortConn = () => conn.abort();
        stop.signal.addEventListener("abort", abortConn, { once: true });
        let staleTimer: ReturnType<typeof setTimeout> | undefined;
        let stallTimer: ReturnType<typeof setTimeout> | undefined;
        let healthyTimer: ReturnType<typeof setTimeout> | undefined;
        const watch = () => {
          clearTimeout(staleTimer);
          clearTimeout(stallTimer);
          setStale(false);
          staleTimer = setTimeout(() => setStale(true), STALE_AFTER_MS);
          stallTimer = setTimeout(abortConn, STALL_RECONNECT_MS);
        };
        const end = { revoked: false, unauthorized: false };

        try {
          await openSiteStream({
            site,
            token,
            from: seq ?? undefined,
            signal: conn.signal,
            onOpen: () => {
              // Not on accept: a stream that ends at once (an immediate
              // control frame, a bad frame in the replay) must back off.
              healthyTimer = setTimeout(() => {
                attempt = 0;
              }, HEALTHY_AFTER_MS);
              down = "connecting";
              watch();
              setOpenCount((n) => n + 1);
              setHeardSinceOpen(false);
              // Started at the server's head: whatever happened before is unseen.
              if (seq === null) setLogEpoch((n) => n + 1);
              setLink("live");
              // Reload everything shown: events may have been missed while
              // disconnected. Not current until every shown query is back.
              setConnectedAt(Date.now());
              void client.invalidateQueries({ predicate: forSite(site) });
            },
            onFrame: () => {
              watch();
              setHeardSinceOpen(true);
            },
            onEvent: (e) => {
              seq = e.seq;
              setLastSeq(e.seq);
              if (e.kind !== "check_recorded") changedAt(e.seq);
              invalidate(e.kind);
            },
            onControl: (c) => {
              const last = lastSeqOf(c.data);
              if (last !== null) {
                seq = last;
                setLastSeq(last);
                changedAt(last);
              }
              if (c.kind === "revoked") end.revoked = true;
              if (c.kind === "unavailable") down = "unavailable";
              // resync: reconnect from `last_seq`; the reload after
              // reconnecting refetches everything.
              setConnectedAt(null);
              setLink(down);
            },
          });
        } catch (e) {
          if (e instanceof ApiError) {
            if (e.status === 401) end.unauthorized = true;
            // 404: no longer a member (or no such site).
            else if (e.status === 404) end.revoked = true;
            // 422: `from` is beyond the head (the log was reset): start live.
            else if (e.status === 422) {
              seq = null;
              setLastChangeSeq(null);
              setLogEpoch((n) => n + 1);
            }
            else if (e.status === 503 && e.code === "quarantined") down = "unavailable";
          }
          // Anything else is a dropped connection: reconnect.
        } finally {
          clearTimeout(staleTimer);
          clearTimeout(stallTimer);
          clearTimeout(healthyTimer);
          stop.signal.removeEventListener("abort", abortConn);
        }

        if (stop.signal.aborted) return;
        setStale(false);
        setConnectedAt(null);
        if (end.revoked) {
          leave();
          return;
        }
        if (end.unauthorized) {
          setLink("connecting");
          reportUnauthorized(token);
          return;
        }
        setLink(down);
        await sleep(backoffDelay(attempt, random), stop.signal);
        attempt += 1;
      }
    };
    void run();
    return () => {
      stop.abort();
      setLink("connecting");
      setStale(false);
      setConnectedAt(null);
    };
  }, [site, token, client, random]);

  const status: LiveStatus = link === "live" && stale ? "stale" : link;
  const value = useMemo<Live>(
    () => ({
      status,
      lastSeq,
      current: status === "live" && fresh,
      lastChangeSeq,
      logEpoch,
      openCount,
      heardSinceOpen,
    }),
    [status, lastSeq, fresh, lastChangeSeq, logEpoch, openCount, heardSinceOpen],
  );
  return <LiveContext.Provider value={value}>{children}</LiveContext.Provider>;
}

export function useLive(): Live {
  const live = useContext(LiveContext);
  if (live === null) throw new Error("useLive outside LiveProvider");
  return live;
}
