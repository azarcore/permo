import { fireEvent, screen, waitFor, within } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";

import { TOKEN_KEY } from "../api/auth";
import { copy } from "../copy";
import { json, LocationProbe, mockFetch, on, renderApp, type Route } from "../test/harness";
import { crumbsFor } from "./TopBar";

const permit = (id: string, state: string) => ({
  id,
  state,
  work_type: "core/hot-work",
  holder: "ana",
  window: { start: "2026-11-23T08:00:00Z", end: null },
});

const box = (x0: number, y0: number, z0: number, x1: number, y1: number, z1: number) => ({
  type: "box",
  min: { x: x0, y: y0, z: z0 },
  max: { x: x1, y: y1, z: z1 },
});

/** A permit drawn over the level 2 plant room (for its title). */
const withVolume = (p: ReturnType<typeof permit>) => ({
  ...p,
  work_type: "core/gas-line",
  volume: box(1, 1, 5, 3, 3, 7),
  allowed_transitions: [],
});

/** A model and catalog the search can read (rooms, work type names). */
function searchRoutes(): Route[] {
  return [
    on("GET", "/api/sites/s1/model", () =>
      json(200, {
        site: "s1",
        name: "B",
        seq: 3,
        spaces: [
          { id: "L2", name: "Level 2", parent: null, level: true, tags: [], shape: box(0, 0, 4, 20, 20, 8) },
          { id: "L2-plant", name: "Level 2 plant room", parent: "L2", level: false, tags: [], shape: box(0, 0, 4, 10, 10, 8) },
          { id: "L2-office", name: "Level 2 office", parent: "L2", level: false, tags: [], shape: box(10, 0, 4, 20, 10, 8) },
        ],
      }),
    ),
    on("GET", "/api/sites/s1/catalog", () =>
      json(200, {
        seq: 3,
        work_types: [
          { id: "core/hot-work", name: "Hot work" },
          { id: "core/gas-line", name: "Gas-line work" },
        ],
        permit_types: [],
        controls: [],
        override: null,
      }),
    ),
    on("GET", "/api/sites/s1/areas", () => json(200, [])),
  ];
}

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

  it("avatar_initials_are_not_text_so_the_button_name_is_its_label", async () => {
    // axe: a button whose visible text is not in its name (label-content-name-mismatch).
    phone(false);
    mockFetch(...routes([]));
    renderApp("/sites/s1/me");
    const button = await screen.findByRole("button", { name: copy.shell.account });
    await waitFor(() => expect(button).toHaveAttribute("data-initials", "AR"));
    expect(button.textContent).toBe("");
  });

  it("avatar_initials_match_the_overview_avatars", async () => {
    // One initials helper: "Alice (requester)" is "AR" here as in "Today on site".
    phone(false);
    mockFetch(
      on("GET", "/api/sites/s1/members", () => json(200, [{ actor: "ana", name: "Alice (requester)", roles: [] }])),
      ...routes([]),
    );
    renderApp("/sites/s1/me");
    const button = await screen.findByRole("button", { name: copy.shell.account });
    await waitFor(() => expect(button).toHaveAttribute("data-initials", "AR"));
  });

  it("sidebar_and_eyebrow_show_the_site_name_with_the_id_while_loading", async () => {
    phone(false);
    // The model has not loaded: the id stands in.
    mockFetch(
      (req) => (req.url === "/api/sites/s1/model" ? new Promise<Response>(() => undefined) : undefined),
      ...routes([]),
    );
    const first = renderApp("/sites/s1");
    await screen.findByRole("heading", { level: 1, name: copy.overview.title });
    const aside = () => screen.getByRole("navigation", { name: copy.shell.nav }).parentElement as HTMLElement;
    expect(within(aside()).getByText("s1")).toBeInTheDocument();
    first.unmount();

    // Loaded: the sidebar and the page eyebrow both name the site.
    mockFetch(
      on("GET", "/api/sites/s1/model", () => json(200, { site: "s1", name: "Demo building", seq: 3, spaces: [] })),
      ...routes([]),
    );
    renderApp("/sites/s1");
    await screen.findByRole("heading", { level: 1, name: copy.overview.title });
    await waitFor(() => expect(screen.getAllByText("Demo building")).toHaveLength(2));
    expect(within(aside()).getByText("Demo building")).toBeInTheDocument();
    expect(within(aside()).queryByText("s1")).toBeNull();
  });

  it("sidebar_site_card_shows_levels_and_spaces", async () => {
    phone(false);
    const aside = () => screen.getByRole("navigation", { name: copy.shell.nav }).parentElement as HTMLElement;
    // While the model loads: the id, and no guessed count.
    mockFetch(
      (req) => (req.url === "/api/sites/s1/model" ? new Promise<Response>(() => undefined) : undefined),
      ...routes([]),
    );
    const first = renderApp("/sites/s1/me");
    await screen.findByRole("navigation", { name: copy.shell.nav });
    expect(within(aside()).getByText("s1")).toBeInTheDocument();
    expect(within(aside()).queryByText(/levels? ·/)).toBeNull();
    first.unmount();

    const level = (id: string) => ({ id, name: id, parent: null, level: true, tags: [], shape: box(0, 0, 0, 1, 1, 1) });
    const room = (id: string) => ({ id, name: id, parent: "L1", level: false, tags: [], shape: box(0, 0, 0, 1, 1, 1) });
    mockFetch(
      on("GET", "/api/sites/s1/model", () =>
        json(200, { site: "s1", name: "Demo building", seq: 3, spaces: [level("L1"), level("L2"), room("a"), room("b"), room("c")] }),
      ),
      ...routes([]),
    );
    const second = renderApp("/sites/s1/me");
    expect(await within(aside()).findByText("2 levels · 3 spaces")).toBeInTheDocument();
    expect(within(aside()).getByText("Demo building")).toBeInTheDocument();
    // The main content sits in the white canvas.
    expect(screen.getByRole("main").closest("[data-canvas]")).not.toBeNull();
    second.unmount();

    // One of each: singular.
    mockFetch(
      on("GET", "/api/sites/s1/model", () =>
        json(200, { site: "s1", name: "Shed", seq: 3, spaces: [level("L1"), room("a")] }),
      ),
      ...routes([]),
    );
    renderApp("/sites/s1/me");
    expect(await within(aside()).findByText("1 level · 1 space")).toBeInTheDocument();
  });

  it("phone_top_bar_buttons_are_44px", async () => {
    phone(true);
    mockFetch(...routes([]));
    renderApp("/sites/s1/me");
    for (const name of [copy.shell.menu, copy.shell.openSearch]) {
      expect(await screen.findByRole("button", { name })).toHaveClass("size-11");
    }
  });

  it("avatar_and_switch_site_are_44px", async () => {
    // The account avatar (desktop and tablet) and the site card's "Switch
    // site" link (in the phone sheet) are 44 px touch targets.
    phone(false);
    mockFetch(...routes([]));
    const first = renderApp("/sites/s1/me");
    expect(await screen.findByRole("button", { name: copy.shell.account })).toHaveClass("size-11");
    first.unmount();

    phone(true);
    mockFetch(...routes([]));
    renderApp("/sites/s1/me");
    fireEvent.click(await screen.findByRole("button", { name: copy.shell.menu }));
    const sheet = await screen.findByRole("dialog");
    expect(await within(sheet).findByRole("link", { name: copy.shell.switchSite })).toHaveClass("min-h-11");
  });

  it("avatar_label_is_the_member_name_only", async () => {
    // The display name may already carry the role: the label never appends it
    // (roles stay in the account menu), and never shows the id.
    phone(false);
    mockFetch(
      on("GET", "/api/sites/s1/members", () =>
        json(200, [{ actor: "ana", name: "Bob (area authority)", roles: ["area-authority"] }]),
      ),
      ...routes([], [], ["area-authority"]),
    );
    renderApp("/sites/s1/me");
    const bar = await screen.findByRole("banner");
    expect(await within(bar).findByText("Bob (area authority)")).toBeInTheDocument();
    expect(within(bar).queryByText(/·/)).toBeNull();
    expect(within(bar).queryByText(/^ana$/)).toBeNull();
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

  it("sidebar_lists_sections_and_hides_manager_items", async () => {
    phone(false);
    mockFetch(...routes([], [], ["requester"]));
    const first = renderApp("/sites/s1/permits");
    const nav = await screen.findByRole("navigation", { name: copy.shell.nav });
    const link = (name: RegExp) => within(nav).getByRole("link", { name });
    expect(within(nav).getByText(copy.shell.workspace)).toBeInTheDocument();
    expect(link(/^Overview$/)).toHaveAttribute("href", "/sites/s1");
    expect(link(/^Map$/)).toHaveAttribute("href", "/sites/s1/map");
    expect(link(/^Permits/)).toHaveAttribute("href", "/sites/s1/permits");
    expect(link(/^Check here$/)).toHaveAttribute("href", "/sites/s1/check");
    // Help is for everyone, whatever their roles.
    expect(link(/^Help$/)).toHaveAttribute("href", "/sites/s1/help");
    // The current section is marked; Overview is not "current" for every page.
    expect(link(/^Permits/)).toHaveAttribute("aria-current", "page");
    expect(link(/^Overview$/)).not.toHaveAttribute("aria-current");
    // Manager items only for safety managers (the server re-checks).
    expect(within(nav).queryByRole("link", { name: /^Overrides$/ })).toBeNull();
    expect(within(nav).queryByRole("link", { name: /^Areas$/ })).toBeNull();
    // More than one site: a way to switch.
    expect(await screen.findByRole("link", { name: copy.shell.switchSite })).toHaveAttribute("href", "/");
    first.unmount();

    mockFetch(...routes([], [], ["area-authority"]));
    renderApp("/sites/s1/permits");
    const managerNav = await screen.findByRole("navigation", { name: copy.shell.nav });
    expect(await within(managerNav).findByRole("link", { name: /^Overrides$/ })).toHaveAttribute(
      "href",
      "/sites/s1/overrides",
    );
    expect(within(managerNav).getByRole("link", { name: /^Areas$/ })).toHaveAttribute("href", "/sites/s1/areas");
  });

  it("breadcrumb_names_the_isolations_section", () => {
    expect(crumbsFor("/sites/s1/isolations")).toEqual([
      { label: "s1", to: "/sites/s1" },
      { label: "Isolations" },
    ]);
  });

  it("breadcrumb_names_the_people_section", () => {
    expect(crumbsFor("/sites/s1/people")).toEqual([{ label: "s1", to: "/sites/s1" }, { label: "People" }]);
  });

  it("breadcrumb_names_the_gas_tests_section", () => {
    expect(crumbsFor("/sites/s1/gas")).toEqual([{ label: "s1", to: "/sites/s1" }, { label: "Gas tests" }]);
  });

  it("breadcrumb_names_site_section_item", async () => {
    phone(false);
    mockFetch(...routes([]));
    const first = renderApp("/sites/s1/permits/P-1");
    const crumbs = await screen.findByRole("navigation", { name: copy.shell.breadcrumb });
    expect(within(crumbs).getByRole("link", { name: "s1" })).toHaveAttribute("href", "/sites/s1");
    expect(within(crumbs).getByRole("link", { name: "Permits" })).toHaveAttribute("href", "/sites/s1/permits");
    expect(within(crumbs).getByText("P-1")).toHaveAttribute("aria-current", "page");
    first.unmount();

    // A section page: the section is the current crumb; the site home is Overview.
    mockFetch(...routes([]));
    const second = renderApp("/sites/s1/check");
    const check = await screen.findByRole("navigation", { name: copy.shell.breadcrumb });
    expect(within(check).getByText(copy.shell.check)).toHaveAttribute("aria-current", "page");
    expect(within(check).queryByRole("link", { name: copy.shell.check })).toBeNull();
    second.unmount();

    mockFetch(...routes([]));
    renderApp("/sites/s1");
    const home = await screen.findByRole("navigation", { name: copy.shell.breadcrumb });
    expect(within(home).getByText(copy.shell.overview)).toHaveAttribute("aria-current", "page");
  });

  it("search_opens_a_permit", async () => {
    phone(false);
    mockFetch(
      ...searchRoutes(),
      ...routes([
        { ...withVolume(permit("HOT-1", "active")), work_type: "core/hot-work" },
        withVolume(permit("GAS-2", "requested")),
        withVolume(permit("OLD-3", "closed")),
      ]),
    );
    renderApp("/sites/s1/me", { extra: <LocationProbe /> });
    const box = await screen.findByRole("combobox", { name: copy.shell.search });
    // aria-controls names the listbox only while it is shown.
    expect(box).not.toHaveAttribute("aria-controls");
    fireEvent.change(box, { target: { value: "gas" } });
    const list = await screen.findByRole("listbox");
    expect(box).toHaveAttribute("aria-controls", list.id);
    // Matched by id; the title comes from the work type and the room.
    expect(within(list).queryByRole("option", { name: /HOT-1/ })).toBeNull();
    fireEvent.change(box, { target: { value: "hot work" } });
    const option = await within(screen.getByRole("listbox")).findByRole("option", { name: /HOT-1/ });
    expect(option).toHaveTextContent("Hot work in the level 2 plant room");
    fireEvent.click(option);
    await waitFor(() => expect(screen.getByTestId("location")).toHaveTextContent("/sites/s1/permits/HOT-1"));
    // The search closes and clears.
    expect(screen.queryByRole("listbox")).toBeNull();
    expect(box).toHaveValue("");

    // The keyboard picks too.
    fireEvent.change(box, { target: { value: "gas-2" } });
    await screen.findByRole("listbox");
    fireEvent.keyDown(box, { key: "ArrowDown" });
    fireEvent.keyDown(box, { key: "Enter" });
    await waitFor(() => expect(screen.getByTestId("location")).toHaveTextContent("/sites/s1/permits/GAS-2"));
  });

  it("search_says_loading_not_no_match_while_data_loads", async () => {
    phone(false);
    let release: (r: Response) => void = () => undefined;
    mockFetch(
      (req) => (req.url === "/api/sites/s1/model" ? new Promise<Response>((r) => (release = r)) : undefined),
      ...searchRoutes(),
      ...routes([]),
    );
    renderApp("/sites/s1/me");
    const box = await screen.findByRole("combobox", { name: copy.shell.search });
    fireEvent.change(box, { target: { value: "plant" } });
    expect(await screen.findByRole("status")).toHaveTextContent(copy.shell.searchLoading);
    expect(screen.queryByText(copy.shell.searchNone)).toBeNull();
    // Loaded: no match is said so.
    release(json(200, { site: "s1", name: "B", seq: 3, spaces: [] }));
    fireEvent.change(box, { target: { value: "zzz" } });
    await waitFor(() => expect(screen.getByText(copy.shell.searchNone)).toBeInTheDocument());
  });

  it("search_opens_a_room_on_the_map", async () => {
    phone(false);
    mockFetch(...searchRoutes(), ...routes([]));
    renderApp("/sites/s1/me", { extra: <LocationProbe /> });
    const box = await screen.findByRole("combobox", { name: copy.shell.search });
    fireEvent.change(box, { target: { value: "plant" } });
    const option = await within(await screen.findByRole("listbox")).findByRole("option", {
      name: /Level 2 plant room/,
    });
    fireEvent.click(option);
    await waitFor(() => expect(screen.getByTestId("location")).toHaveTextContent("/sites/s1/map?space=L2-plant"));
    // The map opens with that room selected.
    expect(await screen.findByRole("region", { name: "Level 2 plant room" })).toBeInTheDocument();
  });

  it("phone_sidebar_is_a_sheet", async () => {
    phone(true);
    mockFetch(...routes([], [], ["site-admin"]));
    renderApp("/sites/s1/me", { extra: <LocationProbe /> });
    await screen.findByRole("navigation", { name: copy.shell.tabs });
    expect(screen.queryByRole("navigation", { name: copy.shell.nav })).toBeNull();
    // Search sits behind an icon on a phone.
    expect(screen.queryByRole("combobox", { name: copy.shell.search })).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: copy.shell.openSearch }));
    expect(await screen.findByRole("combobox", { name: copy.shell.search })).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: copy.shell.menu }));
    const sheet = await screen.findByRole("dialog");
    // Its close button is a 44px target too.
    expect(within(sheet).getByRole("button", { name: copy.shell.close })).toHaveClass("size-11");
    const nav = within(sheet).getByRole("navigation", { name: copy.shell.nav });
    expect(within(nav).getByRole("link", { name: /^Areas$/ })).toBeInTheDocument();
    fireEvent.click(within(nav).getByRole("link", { name: /^Overview$/ }));
    // Choosing a section closes the sheet.
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(screen.getByTestId("location")).toHaveTextContent(/^\/sites\/s1$/);
  });
});
