// One live stream per open site. Events never change state here: they
// invalidate the matching queries and the screens re-fetch the server's
// views. `current` says whether what the screens show may be called current;
// when it is false every verdict renders grey "not current" (SR-WEB-001).

import {
  hashKey,
  useQueryClient,
  type QueryCache,
  type QueryClient,
  type QueryKey,
} from "@tanstack/react-query";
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
import { DEMO } from "../demo/mode";
import { openSiteStream } from "./stream";

/** "demo": the demo build's recorded sample data; no stream is ever opened. */
export type LiveStatus = "live" | "connecting" | "stale" | "unavailable" | "revoked" | "demo";

export interface Live {
  status: LiveStatus;
  /** Seq of the last event received (null before the first). */
  lastSeq: number | null;
  /**
   * Live, a frame within the last 20 s (by the wall clock), and every shown
   * query re-fetched since connecting. A screen showing a verdict from a
   * query uses `useShownCurrent`, which also checks that query.
   */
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
/**
 * An invalidated query still not re-fetched this long after the
 * invalidation: what it shows is known to be out of date (not current).
 */
export const REFETCH_GRACE_MS = 1_500;
/** The live state is re-evaluated against the wall clock at least this often. */
const CLOCK_CHECK_MS = 1_000;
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
const TrackerContext = createContext<InvalidationTracker | null>(null);

/**
 * When each query of the cache was last invalidated (TanStack Query keeps
 * only the flag). Listeners are told after the time is recorded.
 */
interface InvalidationTracker {
  subscribe(onChange: () => void): () => void;
  invalidatedAt(queryHash: string): number | undefined;
}

function invalidationTracker(cache: QueryCache): InvalidationTracker {
  const at = new Map<string, number>();
  const listeners = new Set<() => void>();
  let unsubscribe: (() => void) | null = null;
  return {
    subscribe(onChange) {
      listeners.add(onChange);
      unsubscribe ??= cache.subscribe((e) => {
        if (e.type === "updated") {
          if (e.action.type === "invalidate") at.set(e.query.queryHash, Date.now());
        } else if (e.type === "removed") {
          at.delete(e.query.queryHash);
        } else {
          // Only a query's state matters here. Not told of other events: a
          // query added while another component renders would update this
          // one during that render.
          return;
        }
        for (const l of listeners) l();
      });
      return () => {
        listeners.delete(onChange);
        if (listeners.size === 0) {
          unsubscribe?.();
          unsubscribe = null;
        }
      };
    },
    invalidatedAt: (queryHash) => at.get(queryHash),
  };
}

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

const ISOLATION_KINDS = new Set([
  "system_defined",
  "system_retired",
  "isolation_planned",
  "point_locked",
  "isolation_verified",
  "isolation_joined",
  "isolation_left",
  "isolation_removed",
  "isolation_lost",
]);

const GAS_KINDS = new Set(["gas_test_recorded", "gas_reported"]);

const TRAINING_KINDS = new Set(["training_recorded", "training_withdrawn"]);

/** The query keys an event of `kind` can change; "all" = every site query. */
function affectedBy(site: string, kind: string): (readonly unknown[])[] | "all" {
  if (kind === "check_recorded" || kind === "site_created") return [];
  if (kind === "ticked") {
    // The clock also ends passing gas tests (a clear space becomes expired)
    // and training (a record becomes expired, a role unusable).
    return [
      keys.permits(site),
      keys.verdictMap(site),
      keys.overrides(site),
      keys.siteEvents(site),
      keys.isolations(site),
      keys.gas(site),
      keys.people(site),
    ];
  }
  if (kind.startsWith("permit_") || kind === "control_confirmed") {
    // A permit that ends leaves its isolations (the certificates' joined lists).
    return [keys.permits(site), keys.verdictMap(site), keys.overrides(site), keys.siteEvents(site), keys.isolations(site)];
  }
  // Gas events change the air of spaces and the tests and reports, re-check
  // sensitive permits and may suspend those that lose their gas evidence
  // (overridden ones too, which changes the overrides report).
  if (GAS_KINDS.has(kind)) {
    return [keys.gas(site), keys.permits(site), keys.verdictMap(site), keys.overrides(site), keys.siteEvents(site)];
  }
  // Training events change people's records and which roles they may use,
  // and the permits' explanations of a holder's training. They never
  // suspend running work (a lapse is checked at the gates).
  if (TRAINING_KINDS.has(kind)) {
    return [keys.people(site), keys.permits(site), keys.siteEvents(site)];
  }
  // Isolation events change systems and certificates, re-check live-need
  // permits and (a lost isolation) suspend joined ones, overridden included.
  if (ISOLATION_KINDS.has(kind)) {
    return [
      keys.isolations(site),
      keys.permits(site),
      keys.verdictMap(site),
      keys.overrides(site),
      keys.siteEvents(site),
    ];
  }
  // Re-checks in an area event can suspend permits, overridden included.
  if (kind.startsWith("area_")) {
    return [keys.areas(site), keys.verdictMap(site), keys.permits(site), keys.overrides(site), keys.siteEvents(site)];
  }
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

/**
 * Whether a verdict shown from the query `queryKey` may be called current:
 * the feed is current (`Live.current`) and the query's data is not known to
 * be out of date. TanStack Query keeps the old data with status "success"
 * while a refetch is retried and while an invalidated query re-fetches, so
 * it is out of date when a fetch attempt has failed (`fetchFailureCount`),
 * when the last fetch failed (status "error"), or when it was invalidated
 * more than REFETCH_GRACE_MS ago and is still not re-fetched (a cached
 * query shown again after an invalidation, a slow refetch). Every screen
 * that shows a verdict from a query decides its colour with this.
 */
export function useShownCurrent(queryKey: QueryKey): boolean {
  const live = useLive();
  const tracker = useContext(TrackerContext);
  if (tracker === null) throw new Error("useShownCurrent outside LiveProvider");
  const client = useQueryClient();
  const cache = client.getQueryCache();
  // Queries here use the default key hash.
  const queryHash = hashKey(queryKey);

  const queryCurrent = useCallback((): boolean | number => {
    const q = cache.get(queryHash);
    if (q === undefined || q.state.status !== "success" || q.state.fetchFailureCount > 0) {
      return false;
    }
    if (!q.state.isInvalidated) return true;
    // Invalidated before it was tracked: when is unknown, so assume long ago.
    const at = tracker.invalidatedAt(queryHash);
    if (at === undefined) return false;
    const left = at + REFETCH_GRACE_MS - Date.now();
    // Still within the grace: current for `left` ms more.
    return left > 0 ? left : false;
  }, [cache, queryHash, tracker]);

  const subscribe = useCallback(
    (onChange: () => void) => {
      let timer: ReturnType<typeof setTimeout> | undefined;
      // Re-evaluated when the grace runs out, not only on cache changes.
      const arm = () => {
        clearTimeout(timer);
        const state = queryCurrent();
        if (typeof state === "number") timer = setTimeout(onChange, state + 1);
      };
      arm();
      const unsubscribe = tracker.subscribe(() => {
        arm();
        onChange();
      });
      return () => {
        clearTimeout(timer);
        unsubscribe();
      };
    },
    [tracker, queryCurrent],
  );
  const snapshot = () => queryCurrent() !== false;
  const current = useSyncExternalStore(subscribe, snapshot, snapshot);
  return live.current && current;
}

type Link = "connecting" | "live" | "unavailable" | "revoked";

export function LiveProvider({
  site,
  children,
  random = Math.random,
  now = Date.now,
}: {
  site: string;
  children: ReactNode;
  /** Source of the backoff jitter (tests pass a fixed one). */
  random?: () => number;
  /** The wall clock the feed's staleness is measured against (tests pass one). */
  now?: () => number;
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
  const tracker = useMemo(() => invalidationTracker(client.getQueryCache()), [client]);
  // Invalidation times are recorded while the site is open, whether or not
  // a screen is reading one.
  useEffect(() => tracker.subscribe(() => undefined), [tracker]);

  useEffect(() => {
    // The demo has no server to stream from: its data is as recorded.
    if (token === null || DEMO) return;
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
        let clockTimer: ReturnType<typeof setInterval> | undefined;
        // Staleness is measured on the wall clock: timers pause while the
        // device sleeps or the page is frozen, so it is also re-checked
        // every second and whenever the page comes back.
        let lastFrameAt: number | null = null;
        const check = () => {
          if (lastFrameAt === null) return;
          const idle = now() - lastFrameAt;
          if (idle >= STALL_RECONNECT_MS) {
            setStale(true);
            abortConn();
          } else {
            setStale(idle >= STALE_AFTER_MS);
          }
        };
        const onPageBack = () => {
          if (document.visibilityState !== "hidden") check();
        };
        const watch = () => {
          lastFrameAt = now();
          clearTimeout(staleTimer);
          clearTimeout(stallTimer);
          setStale(false);
          staleTimer = setTimeout(check, STALE_AFTER_MS);
          stallTimer = setTimeout(check, STALL_RECONNECT_MS);
          if (clockTimer === undefined) {
            clockTimer = setInterval(check, CLOCK_CHECK_MS);
            document.addEventListener("visibilitychange", onPageBack);
            document.addEventListener("resume", check);
            window.addEventListener("pageshow", check);
            window.addEventListener("focus", check);
          }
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
            // Quarantined, or upgraded past the instance serving us: shown as
            // unavailable, retried with backoff (behind a load balancer the
            // reconnect likely lands on a newer instance).
            else if (e.status === 503 && (e.code === "quarantined" || e.code === "upgraded"))
              down = "unavailable";
          }
          // Anything else is a dropped connection: reconnect.
        } finally {
          clearTimeout(staleTimer);
          clearTimeout(stallTimer);
          clearTimeout(healthyTimer);
          clearInterval(clockTimer);
          document.removeEventListener("visibilitychange", onPageBack);
          document.removeEventListener("resume", check);
          window.removeEventListener("pageshow", check);
          window.removeEventListener("focus", check);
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
  }, [site, token, client, random, now]);

  const status: LiveStatus = DEMO ? "demo" : link === "live" && stale ? "stale" : link;
  const value = useMemo<Live>(
    () => ({
      status,
      lastSeq,
      // The demo's recorded data is shown as recorded (verdicts in colour).
      current: (status === "live" && fresh) || status === "demo",
      lastChangeSeq,
      logEpoch,
      openCount,
      heardSinceOpen,
    }),
    [status, lastSeq, fresh, lastChangeSeq, logEpoch, openCount, heardSinceOpen],
  );
  return (
    <LiveContext.Provider value={value}>
      <TrackerContext.Provider value={tracker}>{children}</TrackerContext.Provider>
    </LiveContext.Provider>
  );
}

export function useLive(): Live {
  const live = useContext(LiveContext);
  if (live === null) throw new Error("useLive outside LiveProvider");
  return live;
}
