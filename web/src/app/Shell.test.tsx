import { fireEvent, screen, waitFor, within } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";

import { TOKEN_KEY } from "../api/auth";
import { copy } from "../copy";
import { json, mockFetch, on, renderApp, type Route } from "../test/harness";

const permit = (id: string, state: string) => ({
  id,
  state,
  work_type: "core/hot-work",
  holder: "ana",
  window: { start: "2026-11-23T08:00:00Z", end: null },
});

function routes(permits: unknown[], extra: Route[] = [], roles = ["requester", "site-admin"]): Route[] {
  return [
    on("GET", "/api/whoami", () => json(200, { actor: "ana", account: "acct" })),
    on("GET", "/api/sites", () =>
      json(200, [
        { site: "s1", roles_of_caller: ["requester", "site-admin"] },
        { site: "s2", roles_of_caller: [] },
      ]),
    ),
    on("GET", "/api/sites/s1", () =>
      json(200, { site: "s1", seq: 3, packs: [], roles_of_caller: roles }),
    ),
    on("GET", "/api/sites/s1/permits", () => json(200, permits)),
    on("GET", "/api/sites/s1/members", () =>
      json(200, [{ actor: "ana", name: "Ana Reyes", roles: ["requester", "site-admin"] }]),
    ),
    on("GET", "/api/sites/s1/model", () => json(200, { site: "s1", name: "B", seq: 3, spaces: [] })),
    on("GET", "/api/sites/s1/catalog", () =>
      json(200, { seq: 3, work_types: [], permit_types: [], controls: [], override: null }),
    ),
    ...extra,
  ];
}

function phone(matches: boolean) {
  vi.stubGlobal(
    "matchMedia",
    vi.fn((query: string) => ({
      matches: matches && query === "(max-width: 767px)",
      media: query,
      addEventListener: () => undefined,
      removeEventListener: () => undefined,
    })),
  );
}

beforeEach(() => {
  sessionStorage.setItem(TOKEN_KEY, "tok");
});

describe("shell", () => {
  it("tab_bar_links", async () => {
    phone(true);
    mockFetch(...routes([]));
    renderApp("/sites/s1/me");
    const bar = await screen.findByRole("navigation", { name: copy.shell.tabs });
    const link = (name: RegExp) => within(bar).getByRole("link", { name });
    expect(link(/^Map/)).toHaveAttribute("href", "/sites/s1/map");
    expect(link(/^Check here/)).toHaveAttribute("href", "/sites/s1/check");
    expect(link(/^Permits/)).toHaveAttribute("href", "/sites/s1/permits");
    expect(link(/^Me/)).toHaveAttribute("href", "/sites/s1/me");
    // The top nav is not shown on a phone.
    expect(screen.queryByRole("navigation", { name: copy.shell.nav })).toBeNull();
  });

  it("desktop_has_top_nav_and_no_tab_bar", async () => {
    phone(false);
    mockFetch(...routes([]));
    renderApp("/sites/s1/me");
    expect(await screen.findByRole("navigation", { name: copy.shell.nav })).toBeInTheDocument();
    expect(screen.queryByRole("navigation", { name: copy.shell.tabs })).toBeNull();
  });

  it("permits_count_excludes_ended", async () => {
    phone(false);
    mockFetch(
      ...routes([
        permit("P-1", "requested"),
        permit("P-2", "active"),
        permit("P-3", "approved"),
        permit("P-4", "closed"),
      ]),
    );
    renderApp("/sites/s1/me");
    const nav = await screen.findByRole("navigation", { name: copy.shell.nav });
    expect(await within(nav).findByRole("link", { name: "Permits 3" })).toBeInTheDocument();
  });

  it("permits_count_counts_expired_ignores_rejected_cancelled", async () => {
    phone(false);
    mockFetch(
      ...routes([
        permit("P-1", "active"),
        permit("P-2", "expired"),
        permit("P-3", "rejected"),
        permit("P-4", "cancelled"),
      ]),
    );
    renderApp("/sites/s1/me");
    const nav = await screen.findByRole("navigation", { name: copy.shell.nav });
    expect(await within(nav).findByRole("link", { name: "Permits 2" })).toBeInTheDocument();
  });

  it("permits_count_hidden_while_loading", async () => {
    phone(false);
    mockFetch(...routes([], [(req) => (req.url === "/api/sites/s1/permits" ? new Promise<Response>(() => undefined) : undefined)]));
    renderApp("/sites/s1/me");
    const nav = await screen.findByRole("navigation", { name: copy.shell.nav });
    expect(within(nav).getByRole("link", { name: copy.shell.permits })).toBeInTheDocument();
  });

  it("me_shows_roles_and_sign_out", async () => {
    phone(true);
    const { seen } = mockFetch(...routes([], [on("POST", "/api/auth/sign-out", () => json(204, null))]));
    renderApp("/sites/s1/me");
    expect(await screen.findByRole("heading", { name: copy.me.title })).toBeInTheDocument();
    expect(await screen.findByText("Ana Reyes")).toBeInTheDocument();
    expect(screen.getByText("s1", { selector: ".me__site" })).toBeInTheDocument();
    expect(screen.getByText("requester")).toBeInTheDocument();
    expect(screen.getByText("site admin")).toBeInTheDocument();
    // More than one site: a way to the site list.
    expect(await screen.findByRole("link", { name: copy.shell.allSites })).toHaveAttribute("href", "/");

    fireEvent.click(screen.getByRole("button", { name: copy.shell.signOut }));
    await waitFor(() => expect(seen.some((r) => r.url === "/api/auth/sign-out")).toBe(true));
    await waitFor(() => expect(sessionStorage.getItem(TOKEN_KEY)).toBeNull());
  });

  it("desktop_account_menu_shows_the_name_never_the_id", async () => {
    phone(false);
    mockFetch(...routes([]));
    renderApp("/sites/s1/me");
    // The account menu is a popover: its content exists once opened.
    fireEvent.click(await screen.findByRole("button", { name: copy.shell.account }));
    expect(await screen.findByText("Signed in as Ana Reyes")).toBeInTheDocument();
    expect(screen.queryByText(/Signed in as ana$/)).toBeNull();
  });

  it("account_menu_says_nothing_while_members_load_and_someone_for_unknown", async () => {
    phone(false);
    mockFetch(
      (req) => (req.url === "/api/sites/s1/members" ? new Promise<Response>(() => undefined) : undefined),
      ...routes([]),
    );
    renderApp("/sites/s1/me");
    await screen.findByRole("navigation", { name: copy.shell.nav });
    fireEvent.click(screen.getByRole("button", { name: copy.shell.account }));
    expect(await screen.findByRole("button", { name: copy.shell.signOut })).toBeInTheDocument();
    expect(screen.queryByText(/Signed in as/)).toBeNull();
    expect(screen.queryByText("ana")).toBeNull();
  });

  it("me_never_shows_the_actor_id", async () => {
    phone(true);
    mockFetch(on("GET", "/api/sites/s1/members", () => json(200, [])), ...routes([]));
    renderApp("/sites/s1/me");
    expect(await screen.findByText("Someone", { selector: ".me__name" })).toBeInTheDocument();
    expect(screen.queryByText("ana")).toBeNull();
  });

  it("me_shows_manager_links_for_safety_managers", async () => {
    phone(true);
    mockFetch(...routes([], [], ["area-authority"]));
    renderApp("/sites/s1/me");
    expect(await screen.findByRole("link", { name: copy.me.overrides })).toHaveAttribute("href", "/sites/s1/overrides");
    expect(screen.getByRole("link", { name: copy.me.areas })).toHaveAttribute("href", "/sites/s1/areas");
  });

  it("me_hides_manager_links_for_requesters", async () => {
    phone(true);
    mockFetch(...routes([], [], ["requester"]));
    renderApp("/sites/s1/me");
    await screen.findByText("requester");
    expect(screen.queryByRole("link", { name: copy.me.overrides })).toBeNull();
    expect(screen.queryByRole("link", { name: copy.me.areas })).toBeNull();
  });
});
