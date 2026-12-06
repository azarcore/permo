import { act, screen, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { TOKEN_KEY } from "../api/auth";
import { copy } from "../copy";
import { json, mockFetch, on, renderApp, type Route } from "../test/harness";

const box = (x0: number, y0: number, z0: number, x1: number, y1: number, z1: number) => ({
  type: "box",
  min: { x: x0, y: y0, z: z0 },
  max: { x: x1, y: y1, z: z1 },
});

const HOUR = 3_600_000;
const iso = (offsetMs: number) => new Date(Date.now() + offsetMs).toISOString().replace(/\.\d{3}Z$/, "Z");

function permit(id: string, state: string, extra: Record<string, unknown> = {}) {
  return {
    id,
    permit_type: "core/gas-line",
    work_type: "core/gas-line",
    holder: "ana",
    state,
    approved: false,
    volume: box(1, 1, 5, 3, 3, 7),
    window: { start: "2026-11-23T08:00:00Z", end: null },
    controls: [],
    allowed_transitions: [],
    can_confirm: [],
    can_override: false,
    blocked: [],
    ...extra,
  };
}

const override = (expiresInMs: number) => ({
  by: "olga",
  category: "fire",
  expires_at: iso(expiresInMs),
  from: "approved",
  reason: "Leak",
  signed_at: iso(-HOUR),
});

function routes(permits: unknown[], areas: unknown[] = [], extra: Route[] = []): Route[] {
  return [
    ...extra,
    on("GET", "/api/whoami", () => json(200, { actor: "ana", account: "acct" })),
    on("GET", "/api/sites", () => json(200, [{ site: "s1", roles_of_caller: ["requester"] }])),
    on("GET", "/api/sites/s1", () => json(200, { site: "s1", seq: 3, packs: [], roles_of_caller: ["requester"] })),
    on("GET", "/api/sites/s1/permits", () => json(200, permits)),
    on("GET", "/api/sites/s1/areas", () => json(200, areas)),
    on("GET", "/api/sites/s1/members", () => json(200, [{ actor: "ana", name: "Ana Reyes", roles: [] }])),
    on("GET", "/api/sites/s1/model", () =>
      json(200, {
        site: "s1",
        name: "B",
        seq: 3,
        spaces: [
          { id: "L2", name: "Level 2", parent: null, level: true, tags: [], shape: box(0, 0, 4, 20, 20, 8) },
          { id: "L2-plant", name: "Level 2 plant room", parent: "L2", level: false, tags: [], shape: box(0, 0, 4, 10, 10, 8) },
        ],
      }),
    ),
    on("GET", "/api/sites/s1/catalog", () =>
      json(200, {
        seq: 3,
        work_types: [{ id: "core/gas-line", name: "Gas-line work" }],
        permit_types: [],
        controls: [],
        override: null,
      }),
    ),
    (req) => (req.url.startsWith("/api/sites/s1/verdict-map?") ? json(200, []) : undefined),
    (req) => (req.url.startsWith("/api/sites/s1/events?") ? json(200, []) : undefined),
  ];
}

/** A number card: its label names it; the value is its big number. */
const card = (label: string) => screen.getByRole("group", { name: label });

beforeEach(() => {
  sessionStorage.setItem(TOKEN_KEY, "tok");
  vi.stubGlobal(
    "matchMedia",
    vi.fn((query: string) => ({
      matches: false,
      media: query,
      addEventListener: () => undefined,
      removeEventListener: () => undefined,
    })),
  );
});

afterEach(() => {
  vi.useRealTimers();
});

describe("overview", () => {
  it("overview_headline_claims_no_count_when_permits_are_not_current", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    mockFetch(...routes([permit("P-1", "requested", { allowed_transitions: ["approve"] })]));
    renderApp("/sites/s1");
    expect(await screen.findByText("One permit is waiting on you.")).toBeInTheDocument();
    // No frame from the feed for over 20 s: the permits shown are not current.
    await act(() => vi.advanceTimersByTimeAsync(21_000));
    expect(screen.getByText(copy.overview.headlineNotCurrent)).toBeInTheDocument();
    expect(screen.queryByText(/waiting on you\./)).toBeNull();
  });

  it("overview_phone_targets_are_44px", async () => {
    mockFetch(...routes([permit("P-1", "requested", { allowed_transitions: ["approve"] })]));
    renderApp("/sites/s1");
    for (const name of [copy.overview.reviewPermits, copy.overview.openMap]) {
      const link = await screen.findByRole("link", { name });
      expect(link.className.split(/\s+/)).toEqual(expect.arrayContaining(["h-11", "md:h-10"]));
    }
    const waiting = screen.getByRole("region", { name: copy.overview.waitingOnYou });
    const all = within(waiting).getByRole("link", { name: copy.overview.viewAll });
    expect(all.className.split(/\s+/)).toEqual(expect.arrayContaining(["min-h-11", "inline-flex", "items-center"]));
  });

  it("overview_counts_from_server_data", async () => {
    mockFetch(
      ...routes(
        [
          permit("P-1", "requested", { allowed_transitions: ["approve"] }),
          permit("P-2", "active"),
          permit("P-3", "active_overridden", { override: override(HOUR) }),
          // An override row on a permit no longer overridden does not count.
          permit("P-4", "approved", { override: override(HOUR) }),
          permit("P-5", "expired", { allowed_transitions: ["close"] }),
          permit("P-6", "closed"),
          permit("P-7", "cancelled"),
        ],
        [
          { area: "A-NOW", label: "Now", volume: box(0, 0, 0, 1, 1, 1), window: { start: iso(-HOUR), end: iso(HOUR) } },
          { area: "A-OPEN", label: "Open", volume: box(0, 0, 0, 1, 1, 1), window: { start: iso(-HOUR), end: null } },
          { area: "A-PAST", label: "Past", volume: box(0, 0, 0, 1, 1, 1), window: { start: iso(-2 * HOUR), end: iso(-HOUR) } },
          { area: "A-SOON", label: "Soon", volume: box(0, 0, 0, 1, 1, 1), window: { start: iso(HOUR), end: null } },
        ],
      ),
    );
    renderApp("/sites/s1");
    expect(await screen.findByRole("heading", { level: 1, name: copy.overview.title })).toBeInTheDocument();
    // Open: not closed, rejected or cancelled (expired still blocks).
    expect(await within(card(copy.overview.openPermits)).findByText("5")).toBeInTheDocument();
    expect(within(card(copy.overview.openPermits)).getByText(copy.overview.openPermitsHint(7))).toBeInTheDocument();
    expect(within(card(copy.overview.waitingOnYou)).getByText("2")).toBeInTheDocument();
    expect(within(card(copy.overview.activeOverrides)).getByText("1")).toBeInTheDocument();
    expect(await within(card(copy.overview.closedAreas)).findByText("2")).toBeInTheDocument();
  });

  it("overview_counts_wait_for_data_never_a_guessed_zero", async () => {
    mockFetch(
      ...routes([], [], [
        (req) =>
          req.url === "/api/sites/s1/permits" || req.url === "/api/sites/s1/areas"
            ? new Promise<Response>(() => undefined)
            : undefined,
      ]),
    );
    renderApp("/sites/s1");
    await screen.findByRole("heading", { level: 1, name: copy.overview.title });
    for (const label of [
      copy.overview.openPermits,
      copy.overview.waitingOnYou,
      copy.overview.activeOverrides,
      copy.overview.closedAreas,
    ]) {
      expect(within(card(label)).queryByText("0")).toBeNull();
      expect(within(card(label)).getByText(copy.overview.loadingValue)).toBeInTheDocument();
    }
  });

  it("waiting_on_you_lists_permits_with_allowed_transitions", async () => {
    mockFetch(
      ...routes([
        permit("P-1", "requested", { allowed_transitions: ["approve", "reject"] }),
        permit("P-2", "active"),
        permit("P-3", "active_overridden", { override: override(HOUR), allowed_transitions: [] }),
      ]),
    );
    renderApp("/sites/s1");
    const waiting = await screen.findByRole("region", { name: copy.overview.waitingOnYou });
    const link = await within(waiting).findByRole("link", { name: /P-1/ });
    expect(link).toHaveAttribute("href", "/sites/s1/permits/P-1");
    expect(within(waiting).getByText("Gas-line work in the level 2 plant room")).toBeInTheDocument();
    expect(within(waiting).queryByRole("link", { name: /P-2/ })).toBeNull();
    expect(within(waiting).queryByRole("link", { name: /P-3/ })).toBeNull();

    // Overrides in effect, each with its countdown to the server's expiry.
    const overrides = screen.getByRole("region", { name: copy.overview.activeOverrides });
    expect(within(overrides).getByRole("link", { name: /P-3/ })).toHaveAttribute("href", "/sites/s1/permits/P-3");
    expect(within(overrides).getByRole("timer")).toHaveTextContent(/^.*Ends in /);
  });

  it("overview_hero_says_what_waits_and_links_on", async () => {
    mockFetch(
      ...routes([
        permit("P-1", "requested", { allowed_transitions: ["approve"] }),
        permit("P-2", "requested", { allowed_transitions: ["approve"] }),
        permit("P-3", "active"),
      ]),
    );
    renderApp("/sites/s1");
    expect(await screen.findByText("Two permits are waiting on you.")).toBeInTheDocument();
    // The verdict map is empty here: no count is claimed.
    expect(screen.getByText(copy.overview.mapNotCurrent)).toBeInTheDocument();
    expect(screen.getByRole("link", { name: copy.overview.reviewPermits })).toHaveAttribute("href", "/sites/s1/permits");
    expect(screen.getByRole("link", { name: copy.overview.openMap })).toHaveAttribute("href", "/sites/s1/map");
    // "Waiting on you" is the one tile filled blue.
    expect(card(copy.overview.waitingOnYou).className).toContain("bg-primary");
    expect(card(copy.overview.openPermits).className).not.toContain("bg-primary");
    // Each row: id, title, requester and window, and a Review link to the permit.
    const waiting = screen.getByRole("region", { name: copy.overview.waitingOnYou });
    const review = within(waiting).getByRole("link", { name: copy.overview.reviewPermit("P-2") });
    expect(review).toHaveAttribute("href", "/sites/s1/permits/P-2");
    expect(review).toHaveTextContent(copy.overview.review);
    expect(within(waiting).getAllByText(new RegExp(copy.overview.requestedBy("Ana Reyes"))).length).toBe(2);
  });

  it("overview_headline_waits_for_permits", async () => {
    mockFetch(
      ...routes([], [], [(req) => (req.url === "/api/sites/s1/permits" ? new Promise<Response>(() => undefined) : undefined)]),
    );
    renderApp("/sites/s1");
    expect(await screen.findByText("Loading…")).toBeInTheDocument();
    expect(screen.queryByText("Nothing is waiting on you.")).toBeNull();
  });

  it("waiting_on_you_counts_a_control_to_confirm", async () => {
    // Only a control to confirm is open: the permit still waits on the caller.
    mockFetch(
      ...routes([
        permit("P-1", "approved", { approved: true, can_confirm: ["fire-watch"] }),
        permit("P-2", "active"),
      ]),
    );
    renderApp("/sites/s1");
    expect(await screen.findByRole("heading", { level: 1, name: copy.overview.title })).toBeInTheDocument();
    expect(await within(card(copy.overview.waitingOnYou)).findByText("1")).toBeInTheDocument();
    const waiting = screen.getByRole("region", { name: copy.overview.waitingOnYou });
    expect(await within(waiting).findByRole("link", { name: /P-1/ })).toHaveAttribute("href", "/sites/s1/permits/P-1");
    expect(within(waiting).queryByRole("link", { name: /P-2/ })).toBeNull();
  });

  it("overview_row_link_has_a_full_strength_focus_ring", async () => {
    mockFetch(...routes([permit("P-1", "requested", { allowed_transitions: ["approve"] })]));
    renderApp("/sites/s1");
    const waiting = await screen.findByRole("region", { name: copy.overview.waitingOnYou });
    const link = await within(waiting).findByRole("link", { name: /P-1/ });
    for (const c of ["focus-visible:ring-[3px]", "focus-visible:ring-ring", "focus-visible:ring-inset"])
      expect(link.className.split(/\s+/), c).toContain(c);
  });

  it("waiting_on_you_says_so_when_nothing_waits", async () => {
    mockFetch(...routes([permit("P-2", "active")]));
    renderApp("/sites/s1");
    const waiting = await screen.findByRole("region", { name: copy.overview.waitingOnYou });
    expect(await within(waiting).findByText(copy.overview.waitingNone)).toBeInTheDocument();
    const overrides = screen.getByRole("region", { name: copy.overview.activeOverrides });
    expect(within(overrides).getByText(copy.overview.overridesNone)).toBeInTheDocument();
  });

  it("overview_permits_failure_shows_an_alert_with_retry_not_loading", async () => {
    let fail = true;
    mockFetch(
      ...routes([permit("P-1", "requested", { allowed_transitions: ["approve"] })], [], [
        (req) =>
          fail && req.url === "/api/sites/s1/permits" ? json(500, { error: "internal", message: "boom" }) : undefined,
      ]),
    );
    renderApp("/sites/s1");
    const alert = await screen.findByRole("alert");
    for (const label of [copy.overview.openPermits, copy.overview.waitingOnYou, copy.overview.activeOverrides]) {
      expect(within(card(label)).queryByText(copy.overview.loadingValue)).toBeNull();
      expect(within(card(label)).getByText(copy.overview.notLoaded)).toBeInTheDocument();
    }
    // Areas loaded fine: their card counts.
    expect(await within(card(copy.overview.closedAreas)).findByText("0")).toBeInTheDocument();
    const waiting = screen.getByRole("region", { name: copy.overview.waitingOnYou });
    expect(within(waiting).queryByText(copy.permits.loading)).toBeNull();

    fail = false;
    within(alert).getByRole("button", { name: copy.errors.retry }).click();
    expect(await within(waiting).findByRole("link", { name: /P-1/ })).toBeInTheDocument();
    expect(screen.queryByRole("alert")).toBeNull();
  });

  it("overview_areas_failure_affects_only_closed_areas", async () => {
    mockFetch(
      ...routes([permit("P-1", "requested")], [], [
        (req) => (req.url === "/api/sites/s1/areas" ? json(500, { error: "internal", message: "boom" }) : undefined),
      ]),
    );
    renderApp("/sites/s1");
    const alert = await screen.findByRole("alert");
    expect(within(alert).getByRole("button", { name: copy.errors.retry })).toBeInTheDocument();
    expect(within(card(copy.overview.closedAreas)).queryByText(copy.overview.loadingValue)).toBeNull();
    expect(within(card(copy.overview.closedAreas)).getByText(copy.overview.notLoaded)).toBeInTheDocument();
    expect(await within(card(copy.overview.openPermits)).findByText("1")).toBeInTheDocument();
    expect(screen.getAllByRole("alert")).toHaveLength(1);
  });
});
