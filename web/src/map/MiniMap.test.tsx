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
};

const decision = (verdict: string) => ({ verdict, reasons: [], controls: [] });

function routes(verdicts: Record<string, string>): Route[] {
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
        spaces: [
          { id: "L1", name: "Level 1", parent: null, level: true, tags: [], shape: box(0, 0, 0, 20, 20, 4) },
          { id: "L1-shop", name: "Level 1 shop", parent: "L1", level: false, tags: [], shape: box(0, 0, 0, 10, 10, 4) },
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
    // The link's name is the label alone: the visible caption is hidden from it (axe label-content-name-mismatch).
    expect(map.querySelector('span[aria-hidden="true"]')).not.toBeNull();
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
