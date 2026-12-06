import { useQuery, type QueryClient } from "@tanstack/react-query";
import { act, fireEvent, render, screen } from "@testing-library/react";
import type { ReactNode } from "react";
import { MemoryRouter, Route, Routes, useNavigate, useParams } from "react-router";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { TOKEN_KEY, useAuth } from "../api/auth";
import { api } from "../api/client";
import { keys } from "../api/keys";
import { AppProviders, makeQueryClient } from "../app/App";
import { copy } from "../copy";
import { SitePicker } from "../screens/SitePicker";
import { json, mockFetch, renderApp } from "../test/harness";
import { NotLiveBanner, LiveIndicator } from "./LiveIndicator";
import { backoffDelay, LiveProvider, useLive } from "./LiveProvider";

// ---- a controllable server ----------------------------------------------

interface FakeStream {
  url: string;
  headers: Headers;
  push(text: string): void;
  close(): void;
  /** The client closed the connection. */
  cancelled: boolean;
}

/**
 * The stream endpoint of every site: each accepted connection is a new
 * FakeStream. `refusals` answers the next attempts instead: a Response, or
 * "ends" for a stream that is accepted and closed at once.
 */
function streamServer() {
  const streams: FakeStream[] = [];
  const refusals: (Response | "ends")[] = [];
  const route = (url: string, init: RequestInit): Response | undefined => {
    if (!/^\/api\/sites\/[^/]+\/stream(\?|$)/.test(url)) return undefined;
    const refusal = refusals.shift();
    if (refusal instanceof Response) return refusal;
    let ctrl!: ReadableStreamDefaultController<Uint8Array>;
    const enc = new TextEncoder();
    const stream: FakeStream = {
      url,
      headers: new Headers(init.headers),
      push: (text) => ctrl.enqueue(enc.encode(text)),
      close: () => ctrl.close(),
      cancelled: false,
    };
    const body = new ReadableStream<Uint8Array>({
      start(c) {
        ctrl = c;
      },
      cancel() {
        stream.cancelled = true;
      },
    });
    streams.push(stream);
    if (refusal === "ends") stream.close();
    return new Response(body, { status: 200, headers: { "Content-Type": "text/event-stream" } });
  };
  return { streams, refusals, route };
}

type Handler = (url: string, init: RequestInit) => Response | Promise<Response> | undefined;

/** Stubs fetch; counts requests per path; unmatched → 404. */
function stubFetch(...handlers: Handler[]) {
  const count = new Map<string, number>();
  vi.stubGlobal(
    "fetch",
    vi.fn(async (input: RequestInfo | URL, init: RequestInit = {}) => {
      const url = String(input);
      count.set(url, (count.get(url) ?? 0) + 1);
      for (const h of handlers) {
        const res = h(url, init);
        if (res !== undefined) return res;
      }
      return json(404, { error: "not_found", message: "not found" });
    }),
  );
  return (url: string) => count.get(url) ?? 0;
}

const whoami: Handler = (url) =>
  url === "/api/whoami" ? json(200, { actor: "a", account: "b" }) : undefined;

/** Any `/api/data/<name>` read answers `[]`. */
const data: Handler = (url) => (url.startsWith("/api/data/") ? json(200, []) : undefined);

// ---- rendering --------------------------------------------------------------

function Probe() {
  const live = useLive();
  return <output data-testid="live">{`${live.status}|${live.current}|${live.lastSeq ?? "-"}`}</output>;
}

/** A screen holding one site query. */
function Reads({ name, queryKey }: { name: string; queryKey: readonly unknown[] }) {
  useQuery({ queryKey, queryFn: () => api.get<unknown[]>(`/api/data/${name}`) });
  return null;
}

/** Added to the fake clock by the provider's wall clock (a device that slept). */
let clockSkew = 0;
const wallClock = () => Date.now() + clockSkew;

/** The site from the route, one provider per site (as the Shell does). */
const half = () => 0.5;

function SiteLive({ children }: { children?: ReactNode }) {
  const { site = "" } = useParams();
  return (
    <LiveProvider key={site} site={site} random={half} now={wallClock}>
      <Probe />
      <LiveIndicator />
      <NotLiveBanner />
      <Controls />
      {children}
    </LiveProvider>
  );
}

function Controls() {
  const navigate = useNavigate();
  const { signIn } = useAuth();
  return (
    <>
      <button type="button" onClick={() => navigate("/sites/s2")}>
        go to s2
      </button>
      <button type="button" onClick={() => void signIn("ana", "pw")}>
        sign in again
      </button>
    </>
  );
}

function renderLive(children?: ReactNode): QueryClient {
  const client = makeQueryClient();
  client.setDefaultOptions({ queries: { retry: false, refetchOnWindowFocus: false } });
  render(
    <MemoryRouter initialEntries={["/sites/s1"]}>
      <AppProviders client={client}>
        <Routes>
          <Route path="/" element={<SitePicker />} />
          <Route path="/sites/:site" element={<SiteLive>{children}</SiteLive>} />
        </Routes>
      </AppProviders>
    </MemoryRouter>,
  );
  return client;
}

const live = () => screen.getByTestId("live").textContent;
const settle = () => act(() => vi.advanceTimersByTimeAsync(0));
const advance = (ms: number) => act(() => vi.advanceTimersByTimeAsync(ms));

function event(seq: number, kind: string): string {
  return `id: ${seq}\nevent: ${kind}\ndata: ${JSON.stringify({ kind })}\n\n`;
}

beforeEach(() => {
  clockSkew = 0;
  vi.useFakeTimers();
  // No jitter in the app-level tests (renderLive injects its own source).
  vi.spyOn(Math, "random").mockReturnValue(0.5);
  sessionStorage.setItem(TOKEN_KEY, "tok");
});

afterEach(() => {
  vi.useRealTimers();
});

describe("live site stream", () => {
  it("reconnects_from_last_seq", async () => {
    const server = streamServer();
    stubFetch(whoami, data, server.route);
    renderLive();
    await settle();

    expect(server.streams).toHaveLength(1);
    expect(server.streams[0]?.url).toBe("/api/sites/s1/stream");
    expect(server.streams[0]?.headers.get("Authorization")).toBe("Bearer tok");
    expect(live()).toBe("live|true|-");

    server.streams[0]?.push(event(5, "ticked") + event(6, "ticked"));
    await settle();
    expect(live()).toBe("live|true|6");

    // The connection drops: not current at once, reconnect after 1 s.
    server.streams[0]?.close();
    await settle();
    expect(live()).toBe("connecting|false|6");
    await advance(999);
    expect(server.streams).toHaveLength(1);
    await advance(1);
    expect(server.streams).toHaveLength(2);
    expect(server.streams[1]?.url).toBe("/api/sites/s1/stream?from=6");
    await settle();
    expect(live()).toBe("live|true|6");
    await advance(10_000); // up long enough: the backoff starts over

    // Failed attempts back off: 1 s, 2 s, 4 s.
    server.refusals.push(
      json(503, { error: "too_many_streams", message: "busy" }),
      json(503, { error: "too_many_streams", message: "busy" }),
    );
    server.streams[1]?.close();
    await advance(1000); // refused
    await advance(2000); // refused
    expect(live()).toBe("connecting|false|6");
    await advance(3999);
    expect(server.streams).toHaveLength(2);
    await advance(1);
    expect(server.streams).toHaveLength(3);
    expect(server.streams[2]?.url).toBe("/api/sites/s1/stream?from=6");
  });

  it("sr_web_001_stale_feed_turns_verdicts_grey", async () => {
    const server = streamServer();
    stubFetch(whoami, data, server.route);
    renderLive();
    await settle();
    expect(live()).toBe("live|true|-");
    expect(screen.queryByText(copy.live.bannerStale)).not.toBeInTheDocument();

    // 20 s without any frame: stale, not current, banner shown.
    await advance(19_999);
    expect(live()).toBe("live|true|-");
    await advance(1);
    expect(live()).toBe("stale|false|-");
    expect(screen.getByRole("alert")).toHaveTextContent(copy.live.bannerStale);
    expect(screen.getByText(copy.live.notLive)).toBeInTheDocument();

    // A keep-alive comment restores it.
    server.streams[0]?.push(":\n\n");
    await settle();
    expect(live()).toBe("live|true|-");
    expect(screen.queryByText(copy.live.bannerStale)).not.toBeInTheDocument();

    // A stream that stays silent is dropped and reopened.
    await advance(30_000);
    expect(live()).toBe("connecting|false|-");
    await advance(1000);
    expect(server.streams).toHaveLength(2);
  });

  it("stale_after_wall_clock_jump", async () => {
    const server = streamServer();
    stubFetch(whoami, data, server.route);
    renderLive();
    await settle();
    expect(live()).toBe("live|true|-");

    // The device slept 10 minutes: no timer ran, the wall clock moved on.
    // Back on screen: not current at once, and the connection is reopened.
    clockSkew = 10 * 60_000;
    act(() => {
      document.dispatchEvent(new Event("visibilitychange"));
    });
    expect(live()).toMatch(/^(stale|connecting)\|false\|/);
    expect(screen.getByRole("alert")).toBeInTheDocument();
    await settle();
    expect(live()).toBe("connecting|false|-");
    expect(server.streams[0]?.cancelled).toBe(true);
    await advance(1000);
    expect(server.streams).toHaveLength(2);
  });

  it.each([
    ["pageshow", () => window.dispatchEvent(new Event("pageshow"))],
    ["focus", () => window.dispatchEvent(new Event("focus"))],
    ["resume", () => document.dispatchEvent(new Event("resume"))],
  ])("wall_clock_rechecked_on_%s", async (_name, fire) => {
    const server = streamServer();
    stubFetch(whoami, data, server.route);
    renderLive();
    await settle();
    expect(live()).toBe("live|true|-");

    // 25 s passed unseen (a frozen page): stale, not yet dropped.
    clockSkew = 25_000;
    act(fire);
    expect(live()).toBe("stale|false|-");
    expect(server.streams[0]?.cancelled).toBe(false);
    // A frame restores it.
    server.streams[0]?.push(":\n\n");
    await settle();
    expect(live()).toBe("live|true|-");
  });

  it("wall_clock_checked_every_second", async () => {
    const server = streamServer();
    stubFetch(whoami, data, server.route);
    renderLive();
    await settle();
    clockSkew = 25_000;
    // No page event at all: the next once-a-second check notices.
    await advance(1_000);
    expect(live()).toBe("stale|false|-");
    expect(server.streams).toHaveLength(1);
  });

  it("resync_refetches_and_is_not_current_until_done", async () => {
    const server = streamServer();
    let hold: ((res: Response) => void) | null = null;
    let holding = false;
    const permits: Handler = (url) => {
      if (url !== "/api/data/permits") return undefined;
      if (!holding) return json(200, []);
      return new Promise<Response>((resolve) => {
        hold = resolve;
      });
    };
    const fetched = stubFetch(whoami, permits, server.route);
    renderLive(<Reads name="permits" queryKey={keys.permits("s1")} />);
    await settle();
    expect(live()).toBe("live|true|-");
    server.streams[0]?.push(event(6, "ticked"));
    await settle();
    const before = fetched("/api/data/permits");

    holding = true;
    server.streams[0]?.push(`event: resync\ndata: ${JSON.stringify({ missed: 3, last_seq: 6 })}\n\n`);
    server.streams[0]?.close();
    await settle();
    expect(live()).toBe("connecting|false|6");

    await advance(1000);
    expect(server.streams[1]?.url).toBe("/api/sites/s1/stream?from=6");
    // Connected again, but the reload is still in flight.
    expect(live()).toBe("live|false|6");
    expect(fetched("/api/data/permits")).toBe(before + 1);
    expect(screen.getByText(copy.live.updating)).toBeInTheDocument();

    (hold as ((res: Response) => void) | null)?.(json(200, []));
    await settle();
    expect(live()).toBe("live|true|6");
  });

  it("revoked_frame_leaves_site", async () => {
    const server = streamServer();
    const sites: Handler = (url) => (url === "/api/sites" ? json(200, []) : undefined);
    stubFetch(whoami, data, sites, server.route);
    const client = renderLive(<Reads name="permits" queryKey={keys.permits("s1")} />);
    await settle();
    expect(client.getQueryCache().findAll({ queryKey: keys.permits("s1") })).toHaveLength(1);

    server.streams[0]?.push(`event: revoked\ndata: ${JSON.stringify({ last_seq: 3 })}\n\n`);
    server.streams[0]?.close();
    await settle();
    await settle(); // the site list loads

    expect(screen.getByRole("alert")).toHaveTextContent(copy.sites.noAccess);
    expect(screen.queryByTestId("live")).not.toBeInTheDocument();
    // No data of the site is kept, and the stream is not reopened.
    expect(client.getQueryCache().findAll({ queryKey: keys.permits("s1") })).toHaveLength(0);
    await advance(60_000);
    expect(server.streams).toHaveLength(1);
  });

  it("unavailable_shows_site_unavailable", async () => {
    sessionStorage.setItem(TOKEN_KEY, "tok");
    const server = streamServer();
    mockFetch(
      (req) => (req.url === "/api/whoami" ? json(200, { actor: "a", account: "b" }) : undefined),
      (req) =>
        req.url === "/api/sites" ? json(200, [{ site: "s1", roles_of_caller: [] }]) : undefined,
      (req) =>
        req.url === "/api/sites/s1"
          ? json(200, { site: "s1", seq: 1, packs: [], roles_of_caller: [] })
          : undefined,
      (req) => server.route(req.url, { headers: req.headers }),
    );
    renderApp("/sites/s1/map");
    await settle();
    expect(screen.getByText(copy.live.live)).toBeInTheDocument();

    server.streams[0]?.push(
      `event: unavailable\ndata: ${JSON.stringify({ reason: "quarantined", last_seq: 1 })}\n\n`,
    );
    server.streams[0]?.close();
    await settle();
    // The banner is announced (the map's own load errors are alerts too).
    expect(screen.getByText(copy.live.bannerUnavailable).closest('[role="alert"]')).not.toBeNull();
    expect(screen.getByText(copy.live.unavailable)).toBeInTheDocument();

    // Still quarantined on the next attempt: stays unavailable.
    server.refusals.push(json(503, { error: "quarantined", message: "unavailable" }));
    await advance(1000);
    expect(screen.getByText(copy.live.unavailable)).toBeInTheDocument();

    // Released: live again after the reload.
    await advance(2000);
    await settle();
    expect(server.streams).toHaveLength(2);
    expect(server.streams[1]?.url).toBe("/api/sites/s1/stream?from=1");
    expect(screen.getByText(copy.live.live)).toBeInTheDocument();
    expect(screen.queryByText(copy.live.bannerUnavailable)).not.toBeInTheDocument();
  });

  it("upgraded_instance_is_unavailable_then_retried", async () => {
    sessionStorage.setItem(TOKEN_KEY, "tok");
    const server = streamServer();
    mockFetch(
      (req) => (req.url === "/api/whoami" ? json(200, { actor: "a", account: "b" }) : undefined),
      (req) =>
        req.url === "/api/sites" ? json(200, [{ site: "s1", roles_of_caller: [] }]) : undefined,
      (req) =>
        req.url === "/api/sites/s1"
          ? json(200, { site: "s1", seq: 1, packs: [], roles_of_caller: [] })
          : undefined,
      (req) => server.route(req.url, { headers: req.headers }),
    );
    renderApp("/sites/s1/map");
    await settle();
    expect(screen.getByText(copy.live.live)).toBeInTheDocument();

    server.streams[0]?.push(
      `event: unavailable\ndata: ${JSON.stringify({ reason: "upgraded", last_seq: 1 })}\n\n`,
    );
    server.streams[0]?.close();
    await settle();
    // The banner is announced (the map's own load errors are alerts too).
    expect(screen.getByText(copy.live.bannerUnavailable).closest('[role="alert"]')).not.toBeNull();
    expect(screen.getByText(copy.live.unavailable)).toBeInTheDocument();

    // Still upgraded past on the next attempt (the same instance): stays unavailable.
    server.refusals.push(json(503, { error: "upgraded", message: "unavailable" }));
    await advance(1000);
    expect(screen.getByText(copy.live.unavailable)).toBeInTheDocument();

    // A newer instance answers: live again.
    await advance(2000);
    await settle();
    expect(server.streams).toHaveLength(2);
    expect(server.streams[1]?.url).toBe("/api/sites/s1/stream?from=1");
    expect(screen.getByText(copy.live.live)).toBeInTheDocument();
    expect(screen.queryByText(copy.live.bannerUnavailable)).not.toBeInTheDocument();
  });

  it("event_invalidates_matching_queries", async () => {
    const server = streamServer();
    const fetched = stubFetch(whoami, data, server.route);
    const reads = {
      site: keys.site("s1"),
      model: keys.model("s1"),
      catalog: keys.catalog("s1"),
      members: keys.members("s1"),
      areas: keys.areas("s1"),
      overrides: keys.overrides("s1"),
      isolations: keys.isolations("s1"),
      gas: keys.gas("s1"),
      people: keys.people("s1"),
      permits: keys.permits("s1"),
      permit: keys.permit("s1", "p1"),
      verdict: keys.verdictMap("s1", { workType: "hot-work", start: "2026-11-23T08:00:00Z" }),
      other: keys.permits("s2"),
    };
    renderLive(
      Object.entries(reads).map(([name, key]) => <Reads key={name} name={name} queryKey={key} />),
    );
    await settle();
    expect(live()).toBe("live|true|-");

    const counts = () =>
      Object.fromEntries(Object.keys(reads).map((n) => [n, fetched(`/api/data/${n}`)]));
    const refetchedAfter = async (frame: string) => {
      const before = counts();
      server.streams[0]?.push(frame);
      await settle();
      const after = counts();
      return Object.keys(reads).filter((n) => after[n] !== before[n]);
    };

    expect(await refetchedAfter(event(1, "permit_transitioned"))).toEqual([
      "overrides",
      "isolations",
      "permits",
      "permit",
      "verdict",
    ]);
    expect(await refetchedAfter(event(2, "control_confirmed"))).toEqual([
      "overrides",
      "isolations",
      "permits",
      "permit",
      "verdict",
    ]);
    expect(await refetchedAfter(event(3, "ticked"))).toEqual([
      "overrides",
      "isolations",
      "gas",
      "people",
      "permits",
      "permit",
      "verdict",
    ]);
    // An area closure re-checks permits too (they may be suspended, and an
    // overridden one leaves the overrides report's current list).
    expect(await refetchedAfter(event(4, "area_closed"))).toEqual([
      "areas",
      "overrides",
      "permits",
      "permit",
      "verdict",
    ]);
    expect(await refetchedAfter(event(5, "role_revoked"))).toEqual([
      "site",
      "model",
      "catalog",
      "members",
      "areas",
      "overrides",
      "isolations",
      "gas",
      "people",
      "permits",
      "permit",
      "verdict",
    ]);
    expect(await refetchedAfter(event(6, "packs_activated"))).toHaveLength(12);
    expect(await refetchedAfter(event(7, "check_recorded"))).toEqual([]);
    // An isolation event re-checks live-need permits and may suspend joined ones.
    expect(await refetchedAfter(event(8, "isolation_lost"))).toEqual([
      "overrides",
      "isolations",
      "permits",
      "permit",
      "verdict",
    ]);
    // A gas event changes the air and may suspend permits that lose their
    // evidence, overridden ones included.
    expect(await refetchedAfter(event(9, "gas_test_recorded"))).toEqual([
      "overrides",
      "gas",
      "permits",
      "permit",
      "verdict",
    ]);
    expect(await refetchedAfter(event(10, "gas_reported"))).toEqual([
      "overrides",
      "gas",
      "permits",
      "permit",
      "verdict",
    ]);
    // A training event changes people's records and roles, and the permits'
    // holder-training explanations; it never suspends work.
    expect(await refetchedAfter(event(11, "training_recorded"))).toEqual(["people", "permits", "permit"]);
    expect(await refetchedAfter(event(12, "training_withdrawn"))).toEqual(["people", "permits", "permit"]);
    expect(live()).toBe("live|true|12");
  });

  it("stream_401_ends_the_session", async () => {
    const server = streamServer();
    server.refusals.push(json(401, { error: "unauthorized", message: "no" }));
    stubFetch(whoami, data, server.route);
    renderLive();
    await settle();
    expect(sessionStorage.getItem(TOKEN_KEY)).toBeNull();
    await advance(60_000);
    expect(server.streams).toHaveLength(0);
  });
  it("burst_of_events_refetches_once", async () => {
    const server = streamServer();
    const fetched = stubFetch(whoami, data, server.route);
    renderLive(<Reads name="permits" queryKey={keys.permits("s1")} />);
    await settle();
    expect(live()).toBe("live|true|-");
    const before = fetched("/api/data/permits");

    let chunk = "";
    for (let seq = 1; seq <= 50; seq += 1) chunk += event(seq, "ticked");
    server.streams[0]?.push(chunk);
    await settle();
    expect(fetched("/api/data/permits")).toBe(before + 1);
    expect(live()).toBe("live|true|50");
  });

  it("accepted_then_closed_stream_backs_off", async () => {
    const server = streamServer();
    server.refusals.push("ends", "ends", "ends");
    stubFetch(whoami, data, server.route);
    renderLive();
    await settle();
    expect(server.streams).toHaveLength(1);
    // Accepted, then closed at once each time: 1 s, 2 s, 4 s, never 1 s forever.
    await advance(1000);
    expect(server.streams).toHaveLength(2);
    await advance(1999);
    expect(server.streams).toHaveLength(2);
    await advance(1);
    expect(server.streams).toHaveLength(3);
    await advance(3999);
    expect(server.streams).toHaveLength(3);
    await advance(1);
    expect(server.streams).toHaveLength(4);
    expect(live()).toBe("live|true|-");
  });

  it("backoff_has_bounded_jitter", () => {
    expect(backoffDelay(0, () => 0.5)).toBe(1000);
    expect(backoffDelay(0, () => 0)).toBe(800);
    expect(backoffDelay(0, () => 0.999_999)).toBe(1200);
    expect(backoffDelay(3, () => 0.5)).toBe(8000);
    // Capped at 30 s even with the upward spread.
    expect(backoffDelay(10, () => 0.999_999)).toBe(30_000);
    expect(backoffDelay(10, () => 0)).toBe(24_000);
  });

  it("stream_422_reconnects_without_from", async () => {
    const server = streamServer();
    stubFetch(whoami, data, server.route);
    renderLive();
    await settle();
    server.streams[0]?.push(event(9, "ticked"));
    await settle();
    server.refusals.push(json(422, { error: "invalid_input", message: "from is beyond" }));
    server.streams[0]?.close();
    await advance(1000); // refused: 422
    await advance(2000);
    expect(server.streams).toHaveLength(2);
    expect(server.streams[1]?.url).toBe("/api/sites/s1/stream");
  });

  it("stream_404_leaves_site", async () => {
    // A 404 on the stream means no longer a member: handled like `revoked`.
    const server = streamServer();
    server.refusals.push(json(404, { error: "not_found", message: "not found" }));
    const sites: Handler = (url) => (url === "/api/sites" ? json(200, []) : undefined);
    stubFetch(whoami, data, sites, server.route);
    renderLive();
    await settle();
    await settle();
    expect(screen.getByRole("alert")).toHaveTextContent(copy.sites.noAccess);
    await advance(60_000);
    expect(server.streams).toHaveLength(0);
  });

  it("site_switch_closes_old_stream", async () => {
    const server = streamServer();
    stubFetch(whoami, data, server.route);
    renderLive();
    await settle();
    expect(server.streams[0]?.url).toBe("/api/sites/s1/stream");
    server.streams[0]?.push(event(4, "ticked"));
    await settle();

    fireEvent.click(screen.getByRole("button", { name: "go to s2" }));
    await settle();
    expect(server.streams[0]?.cancelled).toBe(true);
    expect(server.streams).toHaveLength(2);
    // A fresh connection for s2: live from its head, not from s1's seq.
    expect(server.streams[1]?.url).toBe("/api/sites/s2/stream");
    expect(live()).toBe("live|true|-");
  });

  it("token_change_restarts_stream", async () => {
    const server = streamServer();
    const token: Handler = (url) =>
      url === "/api/auth/token" ? json(201, { token_id: "t2", token: "tok-2" }) : undefined;
    stubFetch(whoami, data, token, server.route);
    renderLive();
    await settle();
    expect(server.streams[0]?.headers.get("Authorization")).toBe("Bearer tok");

    fireEvent.click(screen.getByRole("button", { name: "sign in again" }));
    await settle();
    expect(server.streams[0]?.cancelled).toBe(true);
    expect(server.streams).toHaveLength(2);
    expect(server.streams[1]?.headers.get("Authorization")).toBe("Bearer tok-2");
    expect(live()).toBe("live|true|-");
  });
});
