import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";

import { fireEvent, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { act, useEffect, useRef } from "react";
import { useNavigate } from "react-router";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { TOKEN_KEY } from "../api/auth";
import { copy } from "../copy";
import { useSite } from "../api/sites";
import { json, LocationProbe, mockFetch, on, renderApp, type Route, type SeenRequest } from "../test/harness";
import { VIEW_STORAGE_KEY } from "./ViewSwitch";

// jsdom has no WebGL: the lazily loaded 3D view is replaced.
// The stand-in lists the permits it was given to draw, and echoes the
// selection and whether the data is current.
vi.mock("./Scene3D", () => ({
  default: ({
    permits,
    selected,
    current,
  }: {
    permits: { id: string }[];
    selected: string | null;
    current: boolean;
  }) => (
    <div data-testid="scene3d" data-selected={selected ?? ""} data-current={String(current)}>
      {permits.map((p) => p.id).join(",")}
    </div>
  ),
}));

const box = (x0: number, y0: number, z0: number, x1: number, y1: number, z1: number) => ({
  type: "box",
  min: { x: x0, y: y0, z: z0 },
  max: { x: x1, y: y1, z: z1 },
});

const model = {
  site: "s1",
  name: "Demo building",
  seq: 3,
  spaces: [
    { id: "building", name: "Building", parent: null, level: false, tags: [], shape: box(0, 0, 0, 60, 30, 8) },
    { id: "L1", name: "Level 1", parent: "building", level: true, tags: [], shape: box(0, 0, 0, 60, 30, 4) },
    { id: "L1-plant", name: "Level 1 plant room", parent: "L1", level: false, tags: [], shape: box(0, 0, 0, 10, 10, 4) },
    { id: "L2", name: "Level 2", parent: "building", level: true, tags: [], shape: box(0, 0, 4, 60, 30, 8) },
    { id: "L2-plant", name: "Level 2 plant room", parent: "L2", level: false, tags: [], shape: box(0, 0, 4, 10, 10, 8) },
    { id: "L2-office", name: "Level 2 office", parent: "L2", level: false, tags: [], shape: box(20, 0, 4, 40, 15, 8) },
  ],
};

const catalog = {
  seq: 3,
  work_types: [
    { id: "core/hot-work", name: "Hot work" },
    { id: "core/electrical", name: "Electrical work" },
  ],
  permit_types: [],
  controls: [],
  override: null,
};

const permit = {
  id: "P-7",
  permit_type: "core/gas-line",
  work_type: "core/gas-line",
  holder: "actor-1",
  state: "active",
  approved: true,
  volume: box(0, 0, 4, 10, 10, 8),
  window: { start: "2026-11-23T08:00:00Z", end: "2026-11-23T18:00:00Z" },
  controls: [],
  allowed_transitions: [],
  can_confirm: [],
  can_override: false,
  blocked: [],
};

function decision(verdict: string, extra: Record<string, unknown> = {}) {
  return {
    verdict,
    controls: [],
    reasons: [],
    evaluated_at: "2026-11-23T10:00:00Z",
    packs: [],
    ...extra,
  };
}

/** Per-space verdicts the fake server answers with instead (tests change it). */
let overrides: Record<string, string> = {};
let permits: unknown[] = [];

function verdictMap(workType: string) {
  const hot = workType === "core/hot-work";
  const base = verdictMapBase(hot);
  return base.map((v) =>
    overrides[v.space] === undefined
      ? v
      : { ...v, decision: decision(overrides[v.space] ?? "", { reasons: [] }) },
  );
}

function verdictMapBase(hot: boolean) {
  return model.spaces.map((s) => {
    if (s.id === "L2-plant" && hot) {
      return {
        space: s.id,
        name: s.name,
        decision: decision("red", {
          reasons: [
            {
              code: "conflict",
              source: "core/gas-line",
              message: "Gas-line work is active in this space.",
              related: ["permit:P-7"],
            },
          ],
        }),
      };
    }
    if (s.id === "L2-office") {
      return {
        space: s.id,
        name: s.name,
        decision: decision("conditional", {
          controls: [{ kind: "fire-watch", params: {} }],
          reasons: [{ code: "needs_control", source: "core/hot-work", message: "A fire watch is needed.", related: [] }],
        }),
      };
    }
    return { space: s.id, name: s.name, decision: decision("green") };
  });
}

const isVerdictMap = (req: SeenRequest) => req.url.startsWith("/api/sites/s1/verdict-map?");

function siteRoutes(): Route[] {
  return [
    on("GET", "/api/whoami", () => json(200, { actor: "a", account: "b" })),
    on("GET", "/api/sites", () => json(200, [{ site: "s1", roles_of_caller: ["requester"] }])),
    on("GET", "/api/sites/s1", () => json(200, { site: "s1", seq: 3, packs: [], roles_of_caller: ["requester"] })),
    on("GET", "/api/sites/s1/model", () => json(200, model)),
    on("GET", "/api/sites/s1/catalog", () => json(200, catalog)),
    on("GET", "/api/sites/s1/areas", () => json(200, [])),
    on("GET", "/api/sites/s1/isolations", () => json(200, { systems: [], certificates: [] })),
    on("GET", "/api/sites/s1/gas", () => json(200, { gases: [], spaces: [], tests: [], reports: [] })),
    on("GET", "/api/sites/s1/members", () =>
      json(200, [{ actor: "actor-1", name: "Alice (requester)", roles: ["requester"] }]),
    ),
    on("GET", "/api/sites/s1/permits", () => json(200, permits)),
    (req) => {
      if (!isVerdictMap(req)) return undefined;
      const q = new URL(req.url, "http://x").searchParams;
      return json(200, verdictMap(q.get("work_type") ?? ""));
    },
  ];
}

/** A site stream the test can push frames into. */
function pushableStream() {
  let push: (text: string) => void = () => undefined;
  const route: Route = (req) => {
    if (!req.url.startsWith("/api/sites/s1/stream")) return undefined;
    const enc = new TextEncoder();
    const body = new ReadableStream<Uint8Array>({
      start(c) {
        push = (text) => c.enqueue(enc.encode(text));
      },
    });
    return new Response(body, { status: 200, headers: { "Content-Type": "text/event-stream" } });
  };
  return { route, push: (text: string) => push(text) };
}

function verdictRequests(seen: SeenRequest[]): URLSearchParams[] {
  return seen.filter(isVerdictMap).map((r) => new URL(r.url, "http://x").searchParams);
}

/** A row of the list of spaces (the plan's rooms are buttons of the same name). */
const spaceButton = (name: string) =>
  within(screen.getByRole("list", { name: copy.map.spaces })).getByRole("button", {
    name: new RegExp(`^${name}\\b`),
  });

/** Waits until the map shows current verdicts (live, data loaded). */
async function mapReady() {
  const list = await screen.findByRole("list", { name: copy.map.spaces });
  await waitFor(() => expect(within(list).getAllByText(copy.verdict.red)).toHaveLength(1));
  return list;
}

/** Phone: the list shows one level; waits until its verdicts are in. */
async function phoneReady() {
  const list = await screen.findByRole("list", { name: copy.map.spaces });
  await waitFor(() => expect(within(list).getAllByText(copy.verdict.green).length).toBeGreaterThan(0));
}

/** The question "Can I do [work type] [time]?" and its two picker buttons. */
const question = () => screen.getByRole("heading", { level: 1 });
const pickers = () => within(question()).getAllByRole("button");

async function pickWorkType(name: string) {
  await screen.findByRole("heading", { level: 1, name: /Can I do/ });
  fireEvent.click(pickers()[0] as HTMLElement);
  const group = screen.getByRole("group", { name: copy.map.workType });
  fireEvent.click(within(group).getByRole("button", { name }));
}

async function openTime() {
  await screen.findByRole("heading", { level: 1, name: /Can I do/ });
  fireEvent.click(pickers()[1] as HTMLElement);
}

// Plans | 3D is a single-choice toggle group: radios, one checked.
const viewSwitch = () => screen.getByRole("radiogroup", { name: copy.map.viewSwitch });
const chooseView = (name: string) =>
  fireEvent.click(within(viewSwitch()).getByRole("radio", { name }));

beforeEach(() => {
  sessionStorage.setItem(TOKEN_KEY, "tok");
  localStorage.clear();
  sessionStorage.removeItem("permo.mapQuestion.s1");
  overrides = {};
  permits = [permit];
});

afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

const ticked = (seq: number) =>
  `id: ${seq}\nevent: ticked\ndata: ${JSON.stringify({ kind: "ticked" })}\n\n`;

describe("site map", () => {
  it("map_queries_verdict_map_for_selected_work_type_and_time", async () => {
    const { seen } = mockFetch(...siteRoutes());
    renderApp("/sites/s1/map");
    await mapReady();

    const first = verdictRequests(seen).at(-1);
    expect(first?.get("work_type")).toBe("core/hot-work");
    const start = first?.get("start") ?? "";
    expect(start).toMatch(/^\d{4}-\d\d-\d\dT\d\d:\d\d:\d\dZ$/);
    expect(Math.abs(Date.parse(start) - Date.now())).toBeLessThan(60_000);
    // No end chosen: open-ended, as the server reads an absent end.
    expect(first?.has("end")).toBe(false);

    await pickWorkType("Electrical work");
    await waitFor(() =>
      expect(verdictRequests(seen).at(-1)?.get("work_type")).toBe("core/electrical"),
    );
    // The plant room is not red for electrical work.
    await waitFor(() => expect(screen.queryAllByText(copy.verdict.red)).toHaveLength(0));

    await openTime();
    fireEvent.click(screen.getByRole("radio", { name: copy.map.pickTime }));
    fireEvent.change(screen.getByLabelText(copy.map.at), {
      target: { value: "2026-12-01T09:30" },
    });
    const picked = new Date("2026-12-01T09:30").toISOString().replace(/\.\d{3}Z$/, "Z");
    await waitFor(() => expect(verdictRequests(seen).at(-1)?.get("start")).toBe(picked));
    const last = seen.filter(isVerdictMap).at(-1);
    // Timestamps are URL-encoded.
    expect(last?.url).toContain(`start=${encodeURIComponent(picked)}`);
    expect(verdictRequests(seen).at(-1)?.get("work_type")).toBe("core/electrical");
    expect(verdictRequests(seen).at(-1)?.has("end")).toBe(false);
  });

  it("map_sends_explicit_end_when_picked", async () => {
    const { seen } = mockFetch(...siteRoutes());
    renderApp("/sites/s1/map");
    await mapReady();
    await openTime();
    fireEvent.click(screen.getByRole("checkbox", { name: copy.map.setEnd }));
    // Offered but empty: still open-ended.
    expect(verdictRequests(seen).at(-1)?.has("end")).toBe(false);
    fireEvent.change(screen.getByLabelText(copy.map.until), {
      target: { value: "2026-12-01T17:00" },
    });
    const end = new Date("2026-12-01T17:00").toISOString().replace(/\.\d{3}Z$/, "Z");
    await waitFor(() => expect(verdictRequests(seen).at(-1)?.get("end")).toBe(end));
    expect(seen.filter(isVerdictMap).at(-1)?.url).toContain(`end=${encodeURIComponent(end)}`);

    // Cleared again: open-ended.
    fireEvent.change(screen.getByLabelText(copy.map.until), { target: { value: "" } });
    await waitFor(() => expect(verdictRequests(seen).at(-1)?.has("end")).toBe(false));
  });

  it("expired_permit_still_outlined", async () => {
    // Expired and awaiting-close permits still block until closed.
    permits = ["draft", "active", "expired", "awaiting_close", "closed", "rejected", "cancelled"].map(
      (state) => ({ ...permit, id: `P-${state}`, state }),
    );
    mockFetch(...siteRoutes());
    renderApp("/sites/s1/map");
    await mapReady();
    await screen.findByRole("radiogroup", { name: copy.map.viewSwitch });
    chooseView(copy.map.view3dName);
    const scene = await screen.findByTestId("scene3d");
    await waitFor(() => expect(scene.textContent).toContain("P-expired"));
    const drawn = (scene.textContent ?? "").split(",");
    expect(drawn).toEqual(["P-draft", "P-active", "P-expired", "P-awaiting_close"]);
  });

  it("open_panel_updates_on_live_change", async () => {
    const stream = pushableStream();
    mockFetch(stream.route, ...siteRoutes());
    renderApp("/sites/s1/map");
    await mapReady();
    fireEvent.click(spaceButton("Level 2 plant room"));
    const panel = await screen.findByRole("region", { name: "Level 2 plant room" });
    expect(within(panel).getByText(copy.answer.verdict.red)).toBeInTheDocument();

    // The server's decision changes (the gas-line permit closed).
    overrides = { "L2-plant": "green" };
    stream.push(ticked(10));
    await waitFor(() => expect(within(panel).getByText(copy.answer.verdict.green)).toBeInTheDocument());
    expect(within(panel).queryByText(copy.answer.verdict.red)).toBeNull();
    expect(within(panel).queryByText("Gas-line work is active in this space.")).toBeNull();
  });

  it("open_panel_greys_when_feed_stale", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    mockFetch(...siteRoutes());
    renderApp("/sites/s1/map");
    await mapReady();
    fireEvent.click(spaceButton("Level 2 plant room"));
    const panel = await screen.findByRole("region", { name: "Level 2 plant room" });
    expect(within(panel).getByText(copy.answer.verdict.red)).toBeInTheDocument();

    // No frame (not even a keep-alive) for over 20 s.
    await act(() => vi.advanceTimersByTimeAsync(21_000));
    expect(within(panel).getByText(copy.answer.verdict.unknown)).toBeInTheDocument();
    expect(within(panel).queryByText(copy.answer.verdict.red)).toBeNull();
    expect(within(panel).getByText(copy.decision.notCurrent)).toBeInTheDocument();
    expect(screen.getByText(copy.live.bannerStale)).toBeInTheDocument();
  });

  it("retrying_refetch_greys_map", async () => {
    const stream = pushableStream();
    let failing = false;
    const { seen } = mockFetch(
      stream.route,
      (req) => (failing && isVerdictMap(req) ? json(503, { error: "busy", message: "busy" }) : undefined),
      ...siteRoutes(),
    );
    // The app's own retry policy: 5xx is retried twice, with a backoff.
    renderApp("/sites/s1/map", { retries: true });
    const list = await mapReady();
    const before = verdictRequests(seen).length;

    failing = true;
    stream.push(`id: 12\nevent: area_closed\ndata: ${JSON.stringify({ kind: "area_closed" })}\n\n`);
    await waitFor(() => expect(verdictRequests(seen).length).toBe(before + 1));
    // The refetch failed and is being retried: the old map is out of date.
    await waitFor(() => expect(within(list).getAllByText(copy.verdict.unknown)).toHaveLength(6));
    expect(within(list).queryByText(copy.verdict.red)).toBeNull();
    expect(within(list).queryByText(copy.verdict.green)).toBeNull();
    // Still retrying (no error shown yet): the grey is not the error path.
    expect(screen.queryByText(copy.errors.retry)).toBeNull();

    // The retry succeeds: current again.
    failing = false;
    await waitFor(() => expect(within(list).getAllByText(copy.verdict.red)).toHaveLength(1), {
      timeout: 5_000,
    });
    expect(verdictRequests(seen).length).toBe(before + 2);
  });

  it("cached_query_reshown_after_invalidation_greys_until_fresh", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    const stream = pushableStream();
    let release: (() => void) | null = null;
    let holdHot = false;
    mockFetch(
      stream.route,
      (req) => {
        if (!holdHot || !isVerdictMap(req) || !req.url.includes("hot-work")) return undefined;
        return new Promise<Response>((resolve) => {
          release = () => resolve(json(200, verdictMap("core/hot-work")));
        });
      },
      ...siteRoutes(),
    );
    renderApp("/sites/s1/map");
    const list = await mapReady();

    // Away to electrical work: the hot-work map stays cached, unobserved.
    await pickWorkType("Electrical work");
    await waitFor(() => expect(within(list).queryAllByText(copy.verdict.red)).toHaveLength(0));
    await waitFor(() => expect(within(list).getAllByText(copy.verdict.green)).toHaveLength(5));

    // An event invalidates every verdict map (the cached one is not refetched).
    stream.push(ticked(20));
    await act(() => vi.advanceTimersByTimeAsync(2_000));
    await waitFor(() => expect(within(list).getAllByText(copy.verdict.green)).toHaveLength(5));

    // Back to hot work: the cached map is known to be out of date.
    holdHot = true;
    await pickWorkType("Hot work");
    await waitFor(() => expect(within(list).getAllByText(copy.verdict.unknown)).toHaveLength(6));
    await act(() => vi.advanceTimersByTimeAsync(1_000));
    expect(within(list).getAllByText(copy.verdict.unknown)).toHaveLength(6);
    expect(within(list).queryByText(copy.verdict.red)).toBeNull();

    // The refetch lands: current.
    await waitFor(() => expect(release).not.toBeNull());
    act(() => (release as (() => void) | null)?.());
    await waitFor(() => expect(within(list).getAllByText(copy.verdict.red)).toHaveLength(1));
  });

  it("slow_refetch_after_event_greys_after_grace", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    const stream = pushableStream();
    let release: (() => void) | null = null;
    let hold = false;
    mockFetch(
      stream.route,
      (req) => {
        if (!hold || !isVerdictMap(req)) return undefined;
        return new Promise<Response>((resolve) => {
          release = () => resolve(json(200, verdictMap("core/hot-work")));
        });
      },
      ...siteRoutes(),
    );
    renderApp("/sites/s1/map");
    const list = await mapReady();

    hold = true;
    stream.push(ticked(21));
    await waitFor(() => expect(release).not.toBeNull());
    // A refetch normally lands within the grace: no flicker.
    expect(within(list).getAllByText(copy.verdict.red)).toHaveLength(1);
    // Still not back 1.5 s after the event: grey.
    await act(() => vi.advanceTimersByTimeAsync(1_600));
    expect(within(list).getAllByText(copy.verdict.unknown)).toHaveLength(6);
    act(() => (release as (() => void) | null)?.());
    await waitFor(() => expect(within(list).getAllByText(copy.verdict.red)).toHaveLength(1));
  });

  it("map_requeries_on_ticked_when_time_is_now", async () => {
    const stream = pushableStream();
    const { seen } = mockFetch(stream.route, ...siteRoutes());
    renderApp("/sites/s1/map");
    await mapReady();
    const before = verdictRequests(seen).length;

    stream.push(ticked(9));
    await waitFor(() => expect(verdictRequests(seen).length).toBe(before + 1));
    expect(verdictRequests(seen).at(-1)?.get("work_type")).toBe("core/hot-work");
  });

  it("selecting_space_shows_reasons", async () => {
    mockFetch(...siteRoutes());
    renderApp("/sites/s1/map");
    await mapReady();
    expect(screen.getByText(copy.map.selectHint)).toBeInTheDocument();

    fireEvent.click(spaceButton("Level 2 plant room"));
    const panel = await screen.findByRole("region", { name: "Level 2 plant room" });
    expect(within(panel).getByText(copy.answer.verdict.red)).toBeInTheDocument();
    // The server's own message is one click away (inside Details).
    expect(within(panel).getAllByText("Gas-line work is active in this space.").length).toBeGreaterThan(0);
    expect(within(panel).getByText("core/gas-line")).toBeInTheDocument();
    const link = within(panel).getByRole("link", { name: /P-7/ });
    expect(link).toHaveAttribute("href", "/sites/s1/permits/P-7");

    fireEvent.click(spaceButton("Level 2 office"));
    const office = await screen.findByRole("region", { name: "Level 2 office" });
    expect(within(office).getByText(copy.answer.verdict.conditional)).toBeInTheDocument();
    expect(within(office).getByText("fire watch")).toBeInTheDocument();
  });

  it("permit_card_names_the_holder_not_the_id", async () => {
    mockFetch(...siteRoutes());
    renderApp("/sites/s1/map");
    await mapReady();
    fireEvent.click(spaceButton("Level 2 plant room"));
    const panel = await screen.findByRole("region", { name: "Level 2 plant room" });
    expect(await within(panel).findByText(/Alice \(requester\) holds it/)).toBeInTheDocument();
    expect(within(panel).queryByText(/actor-1/)).toBeNull();
  });

  it("space_list_is_keyboard_navigable", async () => {
    mockFetch(...siteRoutes());
    const user = userEvent.setup();
    renderApp("/sites/s1/map");
    const list = await mapReady();
    const buttons = within(list).getAllByRole("button");
    // One tab stop for the whole list.
    expect(buttons.filter((b) => b.tabIndex === 0)).toHaveLength(1);

    buttons[0]?.focus();
    await user.keyboard("{ArrowDown}");
    expect(buttons[1]).toHaveFocus();
    await user.keyboard("{End}");
    expect(buttons.at(-1)).toHaveFocus();
    await user.keyboard("{Home}");
    expect(buttons[0]).toHaveFocus();

    const plant = spaceButton("Level 2 plant room");
    plant.focus();
    await user.keyboard("{Enter}");
    expect(plant).toHaveAttribute("aria-pressed", "true");
    expect(plant.tabIndex).toBe(0);
    expect(await screen.findByRole("region", { name: "Level 2 plant room" })).toBeInTheDocument();
  });

  it("spaces_without_level_listed_under_other", async () => {
    mockFetch(...siteRoutes());
    renderApp("/sites/s1/map");
    await mapReady();
    const groups = screen.getAllByRole("group");
    const other = groups.find((g) => within(g).queryByText(copy.map.other, { selector: "h3" }));
    expect(other).toBeDefined();
    if (other === undefined) return;
    expect(within(other).getByRole("button", { name: /^Building\b/ })).toBeInTheDocument();
    expect(within(other).queryByRole("button", { name: /plant room/ })).toBeNull();
    const level2 = groups.find((g) => within(g).queryByText("Level 2", { selector: "h3" }));
    expect(level2).toBeDefined();
    if (level2 === undefined) return;
    expect(within(level2).getByRole("button", { name: /^Level 2 plant room\b/ })).toBeInTheDocument();
  });

  it("map_verdicts_grey_when_not_live", async () => {
    mockFetch((req) => {
      if (req.url.startsWith("/api/sites/s1/stream")) {
        return json(503, { error: "busy", message: "busy" });
      }
      return undefined;
    }, ...siteRoutes());
    renderApp("/sites/s1/map");
    const list = await screen.findByRole("list", { name: copy.map.spaces });
    await waitFor(() => expect(within(list).getAllByText(copy.verdict.unknown)).toHaveLength(6));
    expect(within(list).queryByText(copy.verdict.red)).toBeNull();
    expect(within(list).queryByText(copy.verdict.green)).toBeNull();
    expect(screen.getByText(copy.live.bannerConnecting)).toBeInTheDocument();
  });

  it("question_bar_sentence_and_pickers", async () => {
    const { seen } = mockFetch(...siteRoutes());
    renderApp("/sites/s1/map");
    const heading = await screen.findByRole("heading", { level: 1, name: /Can I do/ });
    expect(heading.textContent).toMatch(/Can I do .* right now\?/);
    expect(heading).toHaveTextContent("Can I do Hot work right now?");

    await pickWorkType("Electrical work");
    await waitFor(() =>
      expect(screen.getByRole("heading", { level: 1 })).toHaveTextContent(
        "Can I do Electrical work right now?",
      ),
    );

    await openTime();
    fireEvent.click(screen.getByRole("radio", { name: copy.map.pickTime }));
    // No end until the user asks for one.
    expect(screen.queryByLabelText(copy.map.until)).toBeNull();
    fireEvent.change(screen.getByLabelText(copy.map.at), { target: { value: "2026-12-01T09:30" } });
    const picked = new Date("2026-12-01T09:30").toISOString().replace(/\.\d{3}Z$/, "Z");
    await waitFor(() => expect(verdictRequests(seen).at(-1)?.get("start")).toBe(picked));
    expect(verdictRequests(seen).at(-1)?.get("work_type")).toBe("core/electrical");
    // `until` stays absent until "Set an end".
    expect(verdictRequests(seen).at(-1)?.has("end")).toBe(false);
    expect(screen.queryByLabelText(copy.map.until)).toBeNull();
    expect(screen.getByRole("heading", { level: 1 })).toHaveTextContent(/Can I do Electrical work at /);
    fireEvent.keyDown(screen.getByRole("group", { name: copy.map.time }), { key: "Escape" });
    expect(screen.queryByLabelText(copy.map.at)).toBeNull();
  });

  it("question_survives_leaving_the_map", async () => {
    const { seen } = mockFetch(...siteRoutes());
    const first = renderApp("/sites/s1/map");
    await mapReady();
    await pickWorkType("Electrical work");
    await waitFor(() =>
      expect(screen.getByRole("heading", { level: 1 })).toHaveTextContent("Can I do Electrical work right now?"),
    );
    first.unmount();

    // Back on the map with no query: the question is restored, and still "right now".
    renderApp("/sites/s1/map");
    expect(await screen.findByRole("heading", { level: 1, name: /Can I do/ })).toHaveTextContent(
      "Can I do Electrical work right now?",
    );
    await waitFor(() => expect(verdictRequests(seen).at(-1)?.get("work_type")).toBe("core/electrical"));
    const last = verdictRequests(seen).at(-1);
    expect(last?.get("work_type")).toBe("core/electrical");
    expect(Math.abs(Date.parse(last?.get("start") ?? "") - Date.now())).toBeLessThan(60_000);
  });

  it("question_restore_ignores_unknown_work_types_and_bad_storage", async () => {
    sessionStorage.setItem("permo.mapQuestion.s1", JSON.stringify({ work: "core/gone", at: null, until: null }));
    mockFetch(...siteRoutes());
    renderApp("/sites/s1/map");
    expect(await screen.findByRole("heading", { level: 1, name: /Can I do/ })).toHaveTextContent(
      "Can I do Hot work right now?",
    );
  });

  it("question_restore_clears_when_its_url_write_is_superseded", async () => {
    // The restore writes the question into the URL; a navigation back to the
    // same (question-less) address supersedes it before the screen sees it.
    // The restore must not stay pending for good: the map then shows (and
    // remembers) what its URL asks.
    vi.useFakeTimers({ shouldAdvanceTime: true });
    sessionStorage.setItem(
      "permo.mapQuestion.s1",
      JSON.stringify({ work: "core/electrical", at: null, until: null }),
    );
    function Supersede() {
      const site = useSite("s1");
      const navigate = useNavigate();
      const done = useRef(false);
      useEffect(() => {
        if (site.data === undefined || done.current) return;
        done.current = true;
        navigate("/sites/s1/map", { replace: true });
      }, [site.data, navigate]);
      return null;
    }
    mockFetch(...siteRoutes());
    renderApp("/sites/s1/map", { extra: <><Supersede /><LocationProbe /></> });
    await screen.findByRole("heading", { level: 1, name: /Can I do/ });
    await act(() => vi.advanceTimersByTimeAsync(3_000));
    await waitFor(() =>
      expect(screen.getByRole("heading", { level: 1 })).toHaveTextContent("Can I do Hot work right now?"),
    );
    expect(screen.getByTestId("location")).toHaveTextContent(/^\/sites\/s1\/map$/);
    await waitFor(() =>
      expect(JSON.parse(sessionStorage.getItem("permo.mapQuestion.s1") ?? "null")).toEqual({
        work: null,
        at: null,
        until: null,
      }),
    );
  });

  it("map_opens_the_room_named_in_the_space_query", async () => {
    mockFetch(...siteRoutes());
    renderApp("/sites/s1/map?space=L2-plant");
    await mapReady();
    expect(await screen.findByRole("region", { name: "Level 2 plant room" })).toBeInTheDocument();
    expect(spaceButton("Level 2 plant room")).toHaveAttribute("aria-pressed", "true");
  });

  it("map_ignores_an_unknown_space_in_the_query", async () => {
    mockFetch(...siteRoutes());
    renderApp("/sites/s1/map?space=nowhere");
    await mapReady();
    expect(screen.getByText(copy.map.selectHint)).toBeInTheDocument();
  });

  it("search_selects_a_room_while_on_the_map_and_keeps_the_question", async () => {
    mockFetch(...siteRoutes());
    renderApp("/sites/s1/map", { extra: <LocationProbe /> });
    await mapReady();
    await pickWorkType("Electrical work");
    fireEvent.click(spaceButton("Level 1 plant room"));
    expect(await screen.findByRole("region", { name: "Level 1 plant room" })).toBeInTheDocument();

    const find = async (text: string, room: string) => {
      const input = screen.getByRole("combobox", { name: copy.shell.search });
      fireEvent.change(input, { target: { value: text } });
      fireEvent.click(await within(await screen.findByRole("listbox")).findByRole("option", { name: new RegExp(room) }));
    };
    await find("level 2 plant", "Level 2 plant room");
    expect(await screen.findByRole("region", { name: "Level 2 plant room" })).toBeInTheDocument();
    // The question asked stays.
    expect(screen.getByRole("heading", { level: 1 })).toHaveTextContent("Can I do Electrical work right now?");
    expect(screen.getByTestId("location")).toHaveTextContent("work=core%2Felectrical");

    // Picked by hand, then found again: the search wins again.
    fireEvent.click(spaceButton("Level 1 plant room"));
    expect(await screen.findByRole("region", { name: "Level 1 plant room" })).toBeInTheDocument();
    await find("level 2 plant", "Level 2 plant room");
    expect(await screen.findByRole("region", { name: "Level 2 plant room" })).toBeInTheDocument();
  });

  it("view_switch_keeps_selection_and_grey", async () => {
    const stream = pushableStream();
    vi.useFakeTimers({ shouldAdvanceTime: true });
    mockFetch(stream.route, ...siteRoutes());
    renderApp("/sites/s1/map");
    const list = await mapReady();
    fireEvent.click(spaceButton("Level 2 plant room"));
    expect(await screen.findByRole("region", { name: "Level 2 plant room" })).toBeInTheDocument();

    // The feed goes quiet: nothing shown is current.
    await act(() => vi.advanceTimersByTimeAsync(21_000));
    const allGrey = async () => {
      await waitFor(() => expect(within(list).getAllByText(copy.verdict.unknown)).toHaveLength(6));
      expect(within(list).queryByText(copy.verdict.red)).toBeNull();
      const panel = screen.getByRole("region", { name: "Level 2 plant room" });
      expect(within(panel).getByText(copy.answer.verdict.unknown)).toBeInTheDocument();
      expect(within(panel).queryByText(copy.answer.verdict.red)).toBeNull();
    };
    await allGrey();

    chooseView(copy.map.view3dName);
    const scene = await screen.findByTestId("scene3d");
    expect(scene).toHaveAttribute("data-selected", "L2-plant");
    expect(scene).toHaveAttribute("data-current", "false");
    await allGrey();

    chooseView(copy.map.viewPlans);
    expect(screen.queryByTestId("scene3d")).toBeNull();
    expect(spaceButton("Level 2 plant room")).toHaveAttribute("aria-pressed", "true");
    expect(screen.getByRole("group", { name: copy.plan.sheetLabel("Level 2") })).toBeInTheDocument();
    await allGrey();
  });

  it("view_choice_remembered", async () => {
    mockFetch(...siteRoutes());
    const first = renderApp("/sites/s1/map");
    await screen.findByRole("radiogroup", { name: copy.map.viewSwitch });
    expect(screen.queryByTestId("scene3d")).toBeNull();
    chooseView(copy.map.view3dName);
    await screen.findByTestId("scene3d");
    expect(localStorage.getItem(VIEW_STORAGE_KEY)).toBe("3d");
    first.unmount();

    renderApp("/sites/s1/map");
    expect(await screen.findByTestId("scene3d")).toBeInTheDocument();
    expect(within(viewSwitch()).getByRole("radio", { name: copy.map.view3dName })).toHaveAttribute(
      "aria-checked",
      "true",
    );
  });

  it("view_choice_storage_that_throws_still_shows_plans", async () => {
    const getItem = Storage.prototype.getItem;
    const setItem = Storage.prototype.setItem;
    vi.spyOn(Storage.prototype, "getItem").mockImplementation(function (this: Storage, k: string) {
      if (k === VIEW_STORAGE_KEY) throw new Error("blocked");
      return getItem.call(this, k);
    });
    vi.spyOn(Storage.prototype, "setItem").mockImplementation(function (this: Storage, k: string, v: string) {
      if (k === VIEW_STORAGE_KEY) throw new Error("blocked");
      setItem.call(this, k, v);
    });
    mockFetch(...siteRoutes());
    renderApp("/sites/s1/map");
    await screen.findByRole("radiogroup", { name: copy.map.viewSwitch });
    expect(screen.queryByTestId("scene3d")).toBeNull();
    expect(screen.getByRole("group", { name: copy.plan.sheetLabel("Level 2") })).toBeInTheDocument();
    // Choosing still works for this visit.
    chooseView(copy.map.view3dName);
    expect(await screen.findByTestId("scene3d")).toBeInTheDocument();
    vi.restoreAllMocks();
  });

  it("phone_shows_one_level_with_tabs", async () => {
    vi.stubGlobal(
      "matchMedia",
      vi.fn((query: string) => ({
        matches: query === "(max-width: 767px)",
        media: query,
        addEventListener: () => undefined,
        removeEventListener: () => undefined,
      })),
    );
    mockFetch(...siteRoutes());
    renderApp("/sites/s1/map");
    await phoneReady();
    expect(screen.queryByRole("combobox", { name: copy.map.level })).toBeNull();
    const tabs = screen.getByRole("tablist", { name: copy.map.level });
    expect(within(tabs).queryByRole("tab", { name: copy.map.allLevels })).toBeNull();
    // Starts on the first level.
    expect(within(tabs).getByRole("tab", { name: "Level 1" })).toHaveAttribute("aria-selected", "true");
    expect(screen.getAllByRole("group", { name: /plan$/ })).toHaveLength(1);
    expect(screen.getByRole("group", { name: copy.plan.sheetLabel("Level 1") })).toBeInTheDocument();

    fireEvent.click(within(tabs).getByRole("tab", { name: "Level 2" }));
    expect(screen.getAllByRole("group", { name: /plan$/ })).toHaveLength(1);
    expect(screen.getByRole("group", { name: copy.plan.sheetLabel("Level 2") })).toBeInTheDocument();
    expect(within(tabs).getByRole("tab", { name: "Level 2" })).toHaveTextContent("L2");
  });

  it("phone_starts_on_the_level_of_the_selected_room", async () => {
    vi.stubGlobal(
      "matchMedia",
      vi.fn((query: string) => ({
        matches: true,
        media: query,
        addEventListener: () => undefined,
        removeEventListener: () => undefined,
      })),
    );
    mockFetch(...siteRoutes());
    renderApp("/sites/s1/map");
    await phoneReady();
    // Selecting from the list (which shows the one level) stays on it.
    fireEvent.click(spaceButton("Level 1 plant room"));
    const tabs = screen.getByRole("tablist", { name: copy.map.level });
    expect(within(tabs).getByRole("tab", { name: "Level 1" })).toHaveAttribute("aria-selected", "true");
  });

  it("areas_moved_to_own_screen", async () => {
    mockFetch(...siteRoutes());
    renderApp("/sites/s1/map");
    await mapReady();
    expect(screen.queryByRole("region", { name: "Closed areas" })).toBeNull();
    expect(screen.queryByText("Close an area")).toBeNull();
    // A requester has no link (the server would refuse).
    expect(screen.queryByRole("link", { name: copy.map.areasLink })).toBeNull();
  });

  it("areas_link_for_an_area_authority", async () => {
    mockFetch(
      on("GET", "/api/sites/s1", () =>
        json(200, { site: "s1", seq: 3, packs: [], roles_of_caller: ["area-authority"] }),
      ),
      ...siteRoutes(),
    );
    renderApp("/sites/s1/map");
    await mapReady();
    // The map's own header action (the sidebar has one too).
    const map = screen.getByRole("region", { name: copy.map.title });
    expect(await within(map).findByRole("link", { name: copy.map.areasLink })).toHaveAttribute(
      "href",
      "/sites/s1/areas",
    );
    expect(screen.queryByText("Close an area")).toBeNull();
  });

  it("three_is_lazy_loaded", () => {
    // No module reached by static imports from MapScreen imports three.
    const here = dirname(fileURLToPath(import.meta.url));
    const seen = new Set<string>();
    const offenders: string[] = [];
    const visit = (file: string) => {
      if (seen.has(file)) return;
      seen.add(file);
      const src = readFileSync(file, "utf8");
      for (const m of src.matchAll(/^import\s+(type\s+)?[^;]*?from\s+"([^"]+)";/gms)) {
        const [, isType, spec = ""] = m;
        if (isType !== undefined) continue;
        if (spec === "three" || spec.startsWith("three/") || spec.startsWith("@react-three/")) {
          offenders.push(`${file}: ${spec}`);
        }
        if (spec.startsWith(".")) {
          const base = resolve(dirname(file), spec);
          const found = [".tsx", ".ts", "/index.ts", "/index.tsx"]
            .map((ext) => base + ext)
            .find((p) => {
              try {
                readFileSync(p);
                return true;
              } catch {
                return false;
              }
            });
          if (found !== undefined) visit(found);
        }
      }
    };
    const entry = resolve(here, "MapScreen.tsx");
    visit(entry);
    expect(offenders).toEqual([]);
    expect(seen.has(resolve(here, "Scene3D.tsx"))).toBe(false);
    expect(readFileSync(entry, "utf8")).toMatch(/lazy\(\s*\(\)\s*=>\s*import\("\.\/Scene3D"\)/);
  });
});
