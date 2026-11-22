import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";

import { fireEvent, screen, waitFor, within } from "@testing-library/react";
import { act } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { TOKEN_KEY } from "../api/auth";
import { copy } from "../copy";
import { json, mockFetch, on, renderApp, type Route, type SeenRequest } from "../test/harness";

const box = (x0: number, y0: number, z0: number, x1: number, y1: number, z1: number) => ({
  type: "box",
  min: { x: x0, y: y0, z: z0 },
  max: { x: x1, y: y1, z: z1 },
});

const plantShape = box(0, 0, 4, 10, 10, 8);

const model = {
  site: "s1",
  name: "Demo building",
  seq: 3,
  spaces: [
    { id: "building", name: "Building", parent: null, level: false, tags: [], shape: box(0, 0, 0, 60, 30, 8) },
    { id: "L1", name: "Level 1", parent: "building", level: true, tags: [], shape: box(0, 0, 0, 60, 30, 4) },
    { id: "L1-store", name: "Level 1 store", parent: "L1", level: false, tags: [], shape: box(0, 0, 0, 10, 10, 4) },
    { id: "L2", name: "Level 2", parent: "building", level: true, tags: [], shape: box(0, 0, 4, 60, 30, 8) },
    { id: "L2-plant", name: "Level 2 plant room", parent: "L2", level: false, tags: [], shape: plantShape },
    { id: "yard", name: "Yard", parent: null, level: false, tags: [], shape: box(70, 0, 0, 90, 20, 4) },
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

const redDecision = {
  verdict: "red",
  controls: [],
  reasons: [
    {
      code: "conflict",
      source: "core/gas-line",
      message: "Gas-line work is active in this space.",
      related: ["P-7"],
    },
  ],
  evaluated_at: "2026-11-23T10:00:00Z",
  packs: [],
};

const conditionalDecision = {
  verdict: "conditional",
  controls: [{ kind: "fire-watch", params: { minutes: "60" } }],
  reasons: [
    { code: "needs_control", source: "core/hot-work", message: "A fire watch is needed.", related: [] },
  ],
  evaluated_at: "2026-11-23T10:05:00Z",
  packs: [],
};

function recorded(body: Record<string, unknown>, decision: unknown, seq = 11) {
  return json(201, {
    seq,
    event: {
      kind: "check_recorded",
      by: "ana",
      work_type: body.work_type,
      volume: body.volume,
      window: { start: (body.window as { start: string }).start, end: null },
      now: "2026-11-23T10:00:00Z",
      decision,
    },
  });
}

const isCheck = (req: SeenRequest) => req.method === "POST" && req.url === "/api/sites/s1/checks";

function siteRoutes(checks: Route): Route[] {
  return [
    on("GET", "/api/whoami", () => json(200, { actor: "a", account: "b" })),
    on("GET", "/api/sites", () => json(200, [{ site: "s1", roles_of_caller: ["requester"] }])),
    on("GET", "/api/sites/s1", () => json(200, { site: "s1", seq: 3, packs: [], roles_of_caller: ["requester"] })),
    on("GET", "/api/sites/s1/model", () => json(200, model)),
    on("GET", "/api/sites/s1/catalog", () => json(200, catalog)),
    checks,
  ];
}

const answerWith = (decision: unknown): Route => (req) =>
  isCheck(req) ? recorded(req.body as Record<string, unknown>, decision) : undefined;

/** Picks a space and a work type; resolves to the result region. */
async function checkSpace(space: string, workType: string) {
  fireEvent.click(await screen.findByRole("button", { name: space }));
  fireEvent.click(await screen.findByRole("button", { name: workType }));
  return screen.findByRole("region", { name: space });
}

beforeEach(() => {
  sessionStorage.setItem(TOKEN_KEY, "tok");
});

afterEach(() => {
  vi.useRealTimers();
});

describe("check here", () => {
  it("check_sends_space_shape_and_now", async () => {
    const { seen } = mockFetch(...siteRoutes(answerWith(redDecision)));
    renderApp("/sites/s1/check");

    // Spaces are grouped by level, spaces on no level under "Other".
    const levelTwo = await screen.findByRole("group", { name: "Level 2" });
    expect(within(levelTwo).getByRole("button", { name: "Level 2 plant room" })).toBeInTheDocument();
    const other = screen.getByRole("group", { name: copy.map.other });
    expect(within(other).getByRole("button", { name: "Yard" })).toBeInTheDocument();

    // Search narrows the list.
    fireEvent.change(screen.getByRole("searchbox", { name: copy.check.search }), {
      target: { value: "plant" },
    });
    expect(screen.queryByRole("button", { name: "Yard" })).toBeNull();

    await checkSpace("Level 2 plant room", "Hot work");
    const posts = seen.filter(isCheck);
    expect(posts).toHaveLength(1);
    const body = posts[0]?.body as {
      work_type: string;
      volume: unknown;
      window: Record<string, unknown>;
    };
    expect(body.work_type).toBe("core/hot-work");
    // The space's shape from /model, unchanged.
    expect(body.volume).toEqual(plantShape);
    const start = String(body.window.start);
    expect(start).toMatch(/^\d{4}-\d\d-\d\dT\d\d:\d\d:\d\dZ$/);
    expect(Math.abs(Date.parse(start) - Date.now())).toBeLessThan(60_000);
    // No end: the server reads the window as open-ended (the conservative reading).
    expect("end" in body.window).toBe(false);
    expect(Object.keys(body).sort()).toEqual(["volume", "window", "work_type"]);
  });

  it("check_shows_recorded_decision", async () => {
    let decision: unknown = redDecision;
    const { seen } = mockFetch(
      ...siteRoutes((req) =>
        isCheck(req) ? recorded(req.body as Record<string, unknown>, decision) : undefined,
      ),
    );
    renderApp("/sites/s1/check");

    const result = await checkSpace("Level 2 plant room", "Hot work");
    await waitFor(() => expect(within(result).getByText(copy.verdict.red)).toBeInTheDocument());
    expect(within(result).getByText("Gas-line work is active in this space.")).toBeInTheDocument();
    expect(within(result).getByText("core/gas-line")).toBeInTheDocument();
    expect(within(result).getByText("P-7")).toBeInTheDocument();
    expect(
      within(result).getByText(copy.decision.evaluatedAt(new Date("2026-11-23T10:00:00Z").toLocaleString())),
    ).toBeInTheDocument();
    expect(screen.getByText(copy.check.forWork("Hot work"))).toBeInTheDocument();
    expect(screen.getByText(copy.check.recorded)).toBeInTheDocument();

    // "Check again" records a new check and shows the new decision.
    decision = conditionalDecision;
    fireEvent.click(screen.getByRole("button", { name: copy.check.again }));
    await waitFor(() =>
      expect(within(screen.getByRole("region", { name: "Level 2 plant room" })).getByText(copy.verdict.conditional)).toBeInTheDocument(),
    );
    const again = screen.getByRole("region", { name: "Level 2 plant room" });
    expect(within(again).queryByText(copy.verdict.red)).toBeNull();
    expect(within(again).getByText(copy.decision.controls)).toBeInTheDocument();
    expect(within(again).getByText("fire-watch")).toBeInTheDocument();
    expect(within(again).getByText("A fire watch is needed.")).toBeInTheDocument();
    expect(seen.filter(isCheck)).toHaveLength(2);

    // Another work type: back to the work types for the same space.
    fireEvent.click(screen.getByRole("button", { name: copy.check.otherWork }));
    expect(await screen.findByRole("button", { name: "Electrical work" })).toBeInTheDocument();
    expect(screen.queryByRole("region", { name: "Level 2 plant room" })).toBeNull();
  });

  it("check_late_answer_is_not_shown_for_another_choice", async () => {
    let release: () => void = () => undefined;
    let first = true;
    mockFetch(
      ...siteRoutes((req) => {
        if (!isCheck(req)) return undefined;
        const body = req.body as Record<string, unknown>;
        if (first) {
          first = false;
          // The hot-work answer is held until after electrical was checked.
          return new Promise<Response>((resolve) => {
            release = () => resolve(recorded(body, redDecision, 11));
          });
        }
        return recorded(body, conditionalDecision, 12);
      }),
    );
    renderApp("/sites/s1/check");

    fireEvent.click(await screen.findByRole("button", { name: "Level 2 plant room" }));
    fireEvent.click(await screen.findByRole("button", { name: "Hot work" }));
    expect(await screen.findByText(copy.check.checking)).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: copy.check.otherWork }));
    fireEvent.click(await screen.findByRole("button", { name: "Electrical work" }));
    const result = await screen.findByRole("region", { name: "Level 2 plant room" });
    await waitFor(() => expect(within(result).getByText(copy.verdict.conditional)).toBeInTheDocument());

    await act(async () => release());
    expect(within(result).queryByText(copy.verdict.red)).toBeNull();
    expect(screen.getByText(copy.check.forWork("Electrical work"))).toBeInTheDocument();
  });

  it("check_result_is_void_after_navigating_away", async () => {
    mockFetch(...siteRoutes(answerWith(redDecision)));
    renderApp("/sites/s1/check");
    const result = await checkSpace("Level 2 plant room", "Hot work");
    await waitFor(() => expect(within(result).getByText(copy.verdict.red)).toBeInTheDocument());

    // Leave by the nav link (as the phone's back button would), then pick
    // the same space again: the work types are asked for, no old answer shown.
    fireEvent.click(screen.getByRole("link", { name: copy.shell.check }));
    fireEvent.click(await screen.findByRole("button", { name: "Level 2 plant room" }));
    expect(await screen.findByRole("button", { name: "Hot work" })).toBeInTheDocument();
    expect(screen.queryByRole("region", { name: "Level 2 plant room" })).toBeNull();
    expect(screen.queryByText(copy.verdict.red)).toBeNull();
  });

  it("check_failure_is_an_error_with_retry", async () => {
    let fail = true;
    mockFetch(
      ...siteRoutes((req) => {
        if (!isCheck(req)) return undefined;
        if (fail) return json(500, { error: "internal", message: "boom" });
        return recorded(req.body as Record<string, unknown>, redDecision);
      }),
    );
    renderApp("/sites/s1/check");
    fireEvent.click(await screen.findByRole("button", { name: "Level 2 plant room" }));
    fireEvent.click(await screen.findByRole("button", { name: "Hot work" }));
    expect(await screen.findByRole("alert")).toHaveTextContent(copy.errors.server);
    expect(screen.queryByText(copy.verdict.green)).toBeNull();

    fail = false;
    fireEvent.click(screen.getByRole("button", { name: copy.errors.retry }));
    const result = await screen.findByRole("region", { name: "Level 2 plant room" });
    await waitFor(() => expect(within(result).getByText(copy.verdict.red)).toBeInTheDocument());
  });

  it("check_not_current_is_grey", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    mockFetch(...siteRoutes(answerWith({ ...redDecision, verdict: "green", reasons: [] })));
    renderApp("/sites/s1/check");

    const result = await checkSpace("Level 2 plant room", "Hot work");
    await waitFor(() => expect(within(result).getByText(copy.verdict.green)).toBeInTheDocument());

    // No frame (not even a keep-alive) for over 20 s: the feed is not current.
    await act(() => vi.advanceTimersByTimeAsync(21_000));
    expect(within(result).getByText(copy.verdict.unknown)).toBeInTheDocument();
    expect(within(result).queryByText(copy.verdict.green)).toBeNull();
    expect(result.querySelector(".verdict--green")).toBeNull();
    expect(within(result).getByText(copy.decision.notCurrent)).toBeInTheDocument();
    // When it was decided is still shown.
    expect(
      within(result).getByText(copy.decision.evaluatedAt(new Date("2026-11-23T10:00:00Z").toLocaleString())),
    ).toBeInTheDocument();
  });

  it("check_does_not_load_three", () => {
    // No module reached by static imports from CheckHere imports three, the
    // 3D view or the map screen (which lazily loads it).
    const here = dirname(fileURLToPath(import.meta.url));
    const seen = new Set<string>();
    const offenders: string[] = [];
    const visit = (file: string) => {
      if (seen.has(file)) return;
      seen.add(file);
      const src = readFileSync(file, "utf8");
      if (/\bimport\(/.test(src)) offenders.push(`${file}: dynamic import`);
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
    visit(resolve(here, "CheckHere.tsx"));
    expect(seen.size).toBeGreaterThan(1);
    expect(offenders).toEqual([]);
    expect(seen.has(resolve(here, "../map/Scene3D.tsx"))).toBe(false);
    expect(seen.has(resolve(here, "../map/MapScreen.tsx"))).toBe(false);
  });
});
