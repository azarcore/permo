import { act, fireEvent, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { TOKEN_KEY } from "../api/auth";
import { copy } from "../copy";
import { json, LocationProbe, mockFetch, on, renderApp, type Route, type SeenRequest } from "../test/harness";

const box = (x0: number, y0: number, z0: number, x1: number, y1: number, z1: number) => ({
  type: "box",
  min: { x: x0, y: y0, z: z0 },
  max: { x: x1, y: y1, z: z1 },
});

const permit = {
  id: "P-7",
  permit_type: "core/gas-line",
  work_type: "core/gas-line",
  holder: "ana",
  state: "active",
  approved: true,
  volume: box(0, 0, 4, 10, 10, 8),
  window: { start: "2026-11-23T08:00:00Z", end: null },
  controls: [],
  allowed_transitions: [],
  can_confirm: [],
  can_override: false,
  blocked: [],
};

const decision = (verdict: string) => ({ verdict, reasons: [], controls: [] });

const SPACES = [
  { id: "L1", name: "Level 1", parent: null, level: true, tags: [], shape: box(0, 0, 0, 20, 20, 4) },
  { id: "L1-shop", name: "Level 1 shop", parent: "L1", level: false, tags: [], shape: box(0, 0, 0, 10, 10, 4) },
  { id: "L2", name: "Level 2", parent: null, level: true, tags: [], shape: box(0, 0, 4, 20, 20, 8) },
  { id: "L2-plant", name: "Level 2 plant room", parent: "L2", level: false, tags: [], shape: box(0, 0, 4, 10, 10, 8) },
  { id: "L2-office", name: "Level 2 office", parent: "L2", level: false, tags: [], shape: box(10, 0, 4, 20, 10, 8) },
];

function routes(verdicts: Record<string, string>, spaces: unknown[] = SPACES): Route[] {
  return [
    on("GET", "/api/whoami", () => json(200, { actor: "ana", account: "acct" })),
    on("GET", "/api/sites", () => json(200, [{ site: "s1", roles_of_caller: ["requester"] }])),
    on("GET", "/api/sites/s1", () => json(200, { site: "s1", seq: 3, packs: [], roles_of_caller: ["requester"] })),
    on("GET", "/api/sites/s1/permits", () => json(200, [permit])),
    on("GET", "/api/sites/s1/areas", () => json(200, [])),
    on("GET", "/api/sites/s1/members", () => json(200, [{ actor: "ana", name: "Ana Reyes", roles: [] }])),
    on("GET", "/api/sites/s1/model", () =>
      json(200, {
        site: "s1",
        name: "B",
        seq: 3,
        spaces,
      }),
    ),
    on("GET", "/api/sites/s1/catalog", () =>
      json(200, {
        seq: 3,
        work_types: [
          { id: "core/hot-work", name: "Hot work" },
          { id: "core/electrical", name: "Electrical work" },
        ],
        permit_types: [],
        controls: [],
        override: null,
      }),
    ),
    (req) => {
      if (!req.url.startsWith("/api/sites/s1/verdict-map?")) return undefined;
      return json(
        200,
        Object.entries(verdicts).map(([space, v]) => ({ space, decision: decision(v) })),
      );
    },
  ];
}

const isVerdictMap = (r: SeenRequest) => r.url.startsWith("/api/sites/s1/verdict-map?");

function room(id: string): Element {
  const map = screen.getByRole("link", { name: copy.overview.miniMap });
  const el = map.querySelector(`[data-space="${id}"]`);
  if (el === null) throw new Error(`no room ${id}`);
  return el;
}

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

describe("MiniMap", () => {
  it("minimap_room_without_decision_is_grey", async () => {
    // The plant room has no decision in the server's map.
    mockFetch(...routes({ "L1-shop": "green", "L2-office": "green" }));
    renderApp("/sites/s1");
    await screen.findByRole("link", { name: copy.overview.miniMap });
    await waitFor(() => expect(room("L2-office")).toHaveAttribute("data-verdict", "green"));
    const plant = room("L2-plant");
    expect(plant).toHaveAttribute("data-verdict", "unknown");
    expect(plant.getAttribute("class") ?? "").toContain("[stroke-dasharray:");
    expect(plant.getAttribute("class") ?? "").not.toMatch(/verdict-ok/);
    // The permit is drawn in blue on its level.
    const map = screen.getByRole("link", { name: copy.overview.miniMap });
    // The link holds only the drawing: its name is the label alone (axe label-content-name-mismatch).
    expect(map).toHaveTextContent("");
    const drawn = map.querySelector('[data-permit="P-7"]');
    expect(drawn).not.toBeNull();
    // A blue outline with a light, see-through fill, drawn over the rooms.
    expect(Number(drawn?.getAttribute("fill-opacity"))).toBeGreaterThan(0);
    expect(Number(drawn?.getAttribute("fill-opacity"))).toBeLessThanOrEqual(0.2);
    expect(drawn?.getAttribute("class") ?? "").toContain("stroke-primary");
    expect(drawn?.getAttribute("class") ?? "").not.toMatch(/fill-primary\/\d/);
    const all = [...map.querySelectorAll("[data-space], [data-permit]")];
    expect(all.indexOf(drawn as Element)).toBeGreaterThan(all.indexOf(room("L2-plant")));
    // The hero's summary counts the server's allowed spaces.
    expect(screen.getByText("Right now, hot work is allowed in 2 of 3 spaces.")).toBeInTheDocument();
  });

  it("minimap_greys_when_not_current", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    mockFetch(...routes({ "L1-shop": "green", "L2-plant": "red", "L2-office": "conditional" }));
    renderApp("/sites/s1");
    await screen.findByRole("link", { name: copy.overview.miniMap });
    await waitFor(() => expect(room("L2-plant")).toHaveAttribute("data-verdict", "red"));
    expect(room("L1-shop")).toHaveAttribute("data-verdict", "green");
    expect(screen.getByText("Right now, hot work is allowed in 2 of 3 spaces.")).toBeInTheDocument();

    // No frame from the feed for over 20 s: nothing shown may be called current.
    await act(() => vi.advanceTimersByTimeAsync(21_000));
    for (const id of ["L1-shop", "L2-plant", "L2-office"]) expect(room(id)).toHaveAttribute("data-verdict", "unknown");
    expect(screen.getByText(copy.overview.mapNotCurrent)).toBeInTheDocument();
    expect(screen.queryByText(/is allowed in/)).toBeNull();
  });

  it("minimap_grey_while_the_verdict_map_fails", async () => {
    mockFetch(
      (req) => (isVerdictMap(req) ? json(500, { error: "internal", message: "boom" }) : undefined),
      ...routes({ "L1-shop": "green" }),
    );
    renderApp("/sites/s1");
    await screen.findByRole("link", { name: copy.overview.miniMap });
    await waitFor(() => expect(room("L1-shop")).toBeInTheDocument());
    expect(room("L1-shop")).toHaveAttribute("data-verdict", "unknown");
    expect(screen.getByText(copy.overview.mapNotCurrent)).toBeInTheDocument();
  });

  it("minimap_uses_the_remembered_work_type", async () => {
    sessionStorage.setItem("permo.mapQuestion.s1", JSON.stringify({ work: "core/electrical", at: null, until: null }));
    const { seen } = mockFetch(...routes({ "L1-shop": "green" }));
    renderApp("/sites/s1");
    await screen.findByText("Right now, electrical work is allowed in 1 of 3 spaces.");
    const asked = seen.filter(isVerdictMap).map((r) => new URL(r.url, "http://x").searchParams.get("work_type"));
    expect(asked).toEqual(["core/electrical"]);
    sessionStorage.removeItem("permo.mapQuestion.s1");
  });

  it("map_summary_waits_for_the_model_never_0_of_0", async () => {
    // The verdicts are in and current, but the model has not loaded: no rooms to count.
    mockFetch(
      (req) => (req.url === "/api/sites/s1/model" ? new Promise<Response>(() => undefined) : undefined),
      ...routes({ "L1-shop": "green", "L2-plant": "green" }),
    );
    renderApp("/sites/s1");
    const map = await screen.findByRole("link", { name: copy.overview.miniMap });
    // The caption says "Live" once the verdict map is in and current.
    await waitFor(() => expect(map).toHaveAccessibleDescription(new RegExp(`${copy.overview.miniMapLive}$`)));
    expect(screen.getByText(copy.overview.mapNotCurrent)).toBeInTheDocument();
    expect(screen.queryByText(/is allowed in/)).toBeNull();
    expect(screen.queryByText(/of 0/)).toBeNull();
  });

  it("map_summary_counts_only_rooms_on_a_level", async () => {
    // A yard on no level, and a container on a level: neither is a room the map draws.
    const spaces = [
      ...SPACES,
      { id: "yard", name: "Yard", parent: null, level: false, tags: [], shape: box(30, 0, 0, 40, 10, 4) },
      { id: "L1-wing", name: "Level 1 wing", parent: "L1", level: false, tags: [], shape: box(10, 0, 0, 20, 20, 4) },
      { id: "L1-store", name: "Level 1 store", parent: "L1-wing", level: false, tags: [], shape: box(10, 0, 0, 15, 10, 4) },
    ];
    mockFetch(...routes({ "L1-shop": "green", yard: "green", "L1-wing": "green", "L1-store": "conditional" }, spaces));
    renderApp("/sites/s1");
    expect(await screen.findByText("Right now, hot work is allowed in 2 of 4 spaces.")).toBeInTheDocument();
  });

  it("sidebar_and_summary_count_the_same_spaces", async () => {
    // The demo building's shape: a building container holding three levels, four rooms.
    const s = (id: string, parent: string | null, level: boolean, z0: number) => ({
      id,
      name: id,
      parent,
      level,
      tags: [],
      shape: box(0, 0, z0, level || parent === null ? 20 : 10, 20, z0 + 4),
    });
    const spaces = [
      s("building", null, false, 0),
      s("L1", "building", true, 0),
      s("L2", "building", true, 4),
      s("L3", "building", true, 8),
      s("L2-plant-room", "L2", false, 4),
      s("L2-office", "L2", false, 4),
      s("L1-plant-room", "L1", false, 0),
      s("L3-roof-access", "L3", false, 8),
    ];
    mockFetch(...routes({ "L2-office": "green", building: "green" }, spaces));
    renderApp("/sites/s1");
    expect(await screen.findByText("Right now, hot work is allowed in 1 of 4 spaces.")).toBeInTheDocument();
    const aside = screen.getByRole("navigation", { name: copy.shell.nav }).parentElement as HTMLElement;
    expect(within(aside).getByText("3 levels · 4 spaces")).toBeInTheDocument();
  });

  it("minimap_link_is_described_by_its_caption", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    mockFetch(...routes({ "L1-shop": "green" }));
    renderApp("/sites/s1");
    const map = await screen.findByRole("link", { name: copy.overview.miniMap });
    await waitFor(() => expect(map).toHaveAccessibleDescription(`Hot work · right now ${copy.overview.miniMapLive}`));
    // Not current: the link says so too, not only the drawing.
    await act(() => vi.advanceTimersByTimeAsync(21_000));
    expect(map).toHaveAccessibleDescription(`Hot work · right now ${copy.verdict.unknown}`);
  });

  it("minimap_opens_the_map", async () => {
    mockFetch(...routes({ "L1-shop": "green" }));
    renderApp("/sites/s1", { extra: <LocationProbe /> });
    const map = await screen.findByRole("link", { name: copy.overview.miniMap });
    expect(map).toHaveAttribute("href", "/sites/s1/map");
    fireEvent.click(map);
    await waitFor(() => expect(screen.getByTestId("location")).toHaveTextContent("/sites/s1/map"));
    expect(within(document.body).queryByRole("link", { name: copy.overview.miniMap })).toBeNull();
  });
});
