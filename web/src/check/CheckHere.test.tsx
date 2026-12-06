import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";

import { fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { act } from "react";
import { MemoryRouter, useNavigate, type NavigateFunction } from "react-router";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { TOKEN_KEY } from "../api/auth";
import { AppProviders, makeQueryClient } from "../app/App";
import { AppRoutes } from "../app/routes";
import { copy } from "../copy";
import { answerFor } from "../help/articles";
import { whenShort } from "../permits/format";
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
      related: ["permit:P-7"],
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
    on("GET", "/api/sites/s1/isolations", () => json(200, { systems: [], certificates: [] })),
    on("GET", "/api/sites/s1/catalog", () => json(200, catalog)),
    checks,
    on("GET", "/api/sites/s1/gas", () => json(200, { gases: [], spaces: [], tests: [], reports: [] })),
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

/** Site streams the test opens, feeds and ends; each connection is recorded. */
function streamServer() {
  interface Conn {
    url: string;
    push(text: string): void;
    end(): void;
  }
  const conns: Conn[] = [];
  const route: Route = (req) => {
    if (!req.url.startsWith("/api/sites/s1/stream")) return undefined;
    const enc = new TextEncoder();
    const conn: Conn = { url: req.url, push: () => undefined, end: () => undefined };
    const body = new ReadableStream<Uint8Array>({
      start(c) {
        conn.push = (text) => c.enqueue(enc.encode(text));
        conn.end = () => c.close();
      },
    });
    conns.push(conn);
    return new Response(body, { status: 200, headers: { "Content-Type": "text/event-stream" } });
  };
  return { route, conns };
}

const event = (seq: number, kind: string) =>
  `id: ${seq}\nevent: ${kind}\ndata: ${JSON.stringify({ kind })}\n\n`;

beforeEach(() => {
  sessionStorage.setItem(TOKEN_KEY, "tok");
});

afterEach(() => {
  vi.useRealTimers();
});

describe("check here", () => {
  it("verdict_comes_before_the_locked_out_card", async () => {
    // The plant room is locked out: on a phone the answer is read first,
    // the systems locked out here (and "Report lost isolation") after it.
    const held = {
      systems: [
        {
          id: "gas-supply",
          name: "Gas supply",
          kind: "process",
          serves: ["L2-plant"],
          points: [{ id: "gv-1", name: "Gas valve 1", space: "L2-plant", method: "Close valve, lock and tag" }],
          retired: false,
          held_by: ["C1"],
        },
      ],
      certificates: [
        {
          id: "C1",
          systems: ["gas-supply"],
          state: "verified",
          points: [{ system: "gas-supply", point: "gv-1", locked_by: "u-ian", locked_at: "2026-11-23T08:10:00Z" }],
          joined: [],
          verified_by: "u-ian",
          verified_at: "2026-11-23T08:20:00Z",
          lost: null,
        },
      ],
    };
    mockFetch(on("GET", "/api/sites/s1/isolations", () => json(200, held)), ...siteRoutes(answerWith(redDecision)));
    renderApp("/sites/s1/check");
    const result = await checkSpace("Level 2 plant room", "Hot work");
    const verdict = await within(result).findByText("No.");
    const here = await screen.findByRole("region", { name: "Locked out here" });
    expect(within(here).getByRole("button", { name: "Report lost isolation C1" })).toBeInTheDocument();
    expect(verdict.compareDocumentPosition(here) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
  });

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
    await waitFor(() => expect(within(result).getByText(copy.phone.word.red)).toBeInTheDocument());
    expect(within(result).getAllByText("Gas-line work is active in this space.").length).toBeGreaterThan(0);
    expect(within(result).getByText("core/gas-line")).toBeInTheDocument();
    expect(within(result).getByRole("link", { name: "P-7" })).toHaveAttribute("href", "/sites/s1/permits/P-7");
    expect(
      within(result).getByText(copy.answer.answeredBy(whenShort("2026-11-23T10:00:00Z"))),
    ).toBeInTheDocument();
    expect(screen.getByText(copy.check.forWork("Hot work"))).toBeInTheDocument();
    expect(screen.getByText(copy.check.recorded)).toBeInTheDocument();

    // "Check again" records a new check and shows the new decision.
    decision = conditionalDecision;
    fireEvent.click(screen.getByRole("button", { name: copy.check.again }));
    await waitFor(() =>
      expect(within(screen.getByRole("region", { name: "Level 2 plant room" })).getByText(copy.phone.word.conditional)).toBeInTheDocument(),
    );
    const again = screen.getByRole("region", { name: "Level 2 plant room" });
    expect(within(again).queryByText(copy.phone.word.red)).toBeNull();
    expect(within(again).getByText(copy.answer.controls)).toBeInTheDocument();
    expect(within(again).getByText("fire watch")).toBeInTheDocument();
    expect(within(again).getAllByText("A fire watch is needed.").length).toBeGreaterThan(0);
    expect(seen.filter(isCheck)).toHaveLength(2);

    // Another work type: back to the work types for the same space.
    fireEvent.click(screen.getByRole("button", { name: copy.check.otherWork }));
    expect(await screen.findByRole("button", { name: "Electrical work" })).toBeInTheDocument();
    expect(screen.queryByRole("region", { name: "Level 2 plant room" })).toBeNull();
  });

  it("unsafe_air_reason_has_a_why_link_to_the_unsafe_air_answer", async () => {
    const unsafe = {
      verdict: "red",
      controls: [],
      reasons: [
        {
          code: "atmosphere-unsafe:L2-plant",
          source: "core",
          message: "Level 2 plant room",
          related: ["L2-plant"],
        },
      ],
      evaluated_at: "2026-11-23T10:00:00Z",
      packs: [],
    };
    mockFetch(...siteRoutes(answerWith(unsafe)));
    renderApp("/sites/s1/check");
    const result = await checkSpace("Level 2 plant room", "Hot work");
    await waitFor(() => expect(within(result).getByText(copy.phone.word.red)).toBeInTheDocument());
    // The first is beside the reason under the verdict (the rest are behind "Why").
    const [why] = within(result).getAllByRole("button", { name: copy.help.why });
    fireEvent.click(why as HTMLElement);
    const sheet = await screen.findByRole("dialog");
    expect(within(sheet).getByText(copy.reasons.atmosphereUnsafe("Level 2 plant room"))).toBeInTheDocument();
    expect(
      within(sheet).getByRole("heading", { name: answerFor("atmosphere-unsafe").title }),
    ).toBeInTheDocument();
    // Never a way around unsafe air.
    expect(sheet.textContent?.toLowerCase()).not.toMatch(/override (it|this|the air)/);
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
    await waitFor(() => expect(within(result).getByText(copy.phone.word.conditional)).toBeInTheDocument());

    await act(async () => release());
    expect(within(result).queryByText(copy.phone.word.red)).toBeNull();
    expect(screen.getByText(copy.check.forWork("Electrical work"))).toBeInTheDocument();
  });

  it("check_result_is_void_after_navigating_away", async () => {
    mockFetch(...siteRoutes(answerWith(redDecision)));
    renderApp("/sites/s1/check");
    const result = await checkSpace("Level 2 plant room", "Hot work");
    await waitFor(() => expect(within(result).getByText(copy.phone.word.red)).toBeInTheDocument());

    // Leave by the nav link (the URL loses the space without "Other space"),
    // then pick the same space again: the work types are asked for, the old
    // pick and answer are void.
    fireEvent.click(screen.getByRole("link", { name: copy.shell.check }));
    fireEvent.click(await screen.findByRole("button", { name: "Level 2 plant room" }));
    expect(await screen.findByRole("button", { name: "Hot work" })).toBeInTheDocument();
    expect(screen.queryByRole("region", { name: "Level 2 plant room" })).toBeNull();
    expect(screen.queryByText(copy.phone.word.red)).toBeNull();
  });

  it("check_result_greys_after_later_event", async () => {
    const stream = pushableStream();
    let seq = 11;
    mockFetch(
      stream.route,
      ...siteRoutes((req) =>
        isCheck(req) ? recorded(req.body as Record<string, unknown>, redDecision, seq) : undefined,
      ),
    );
    renderApp("/sites/s1/check");
    // The check is recorded at seq 11.
    const result = await checkSpace("Level 2 plant room", "Hot work");
    await waitFor(() => expect(within(result).getByText(copy.phone.word.red)).toBeInTheDocument());

    // An event before the check changes nothing.
    stream.push(event(10, "permit_transitioned"));
    stream.push(event(11, "check_recorded"));
    await act(() => new Promise((r) => setTimeout(r, 20)));
    expect(within(result).getByText(copy.phone.word.red)).toBeInTheDocument();

    // The site changed after the check: no longer known-current.
    stream.push(event(12, "permit_transitioned"));
    await waitFor(() => expect(within(result).getByText(copy.phone.word.unknown)).toBeInTheDocument());
    expect(within(result).queryByText(copy.phone.word.red)).toBeNull();
    expect(within(result).getByText(copy.check.changed)).toBeInTheDocument();
    expect(within(result).queryByText(copy.decision.notCurrent)).toBeNull();
    expect(screen.getByRole("button", { name: copy.check.again })).toBeEnabled();

    // Checking again (recorded at a later seq) shows the new answer in colour.
    seq = 13;
    fireEvent.click(screen.getByRole("button", { name: copy.check.again }));
    await waitFor(() =>
      expect(
        within(screen.getByRole("region", { name: "Level 2 plant room" })).getByText(copy.phone.word.red),
      ).toBeInTheDocument(),
    );
  });

  it("check_result_stays_after_other_checks", async () => {
    const stream = pushableStream();
    mockFetch(stream.route, ...siteRoutes(answerWith(redDecision)));
    renderApp("/sites/s1/check");
    const result = await checkSpace("Level 2 plant room", "Hot work");
    await waitFor(() => expect(within(result).getByText(copy.phone.word.red)).toBeInTheDocument());

    // Another user's check changes nothing on the site.
    stream.push(event(12, "check_recorded"));
    stream.push(event(13, "check_recorded"));
    await act(() => new Promise((r) => setTimeout(r, 20)));
    expect(within(result).getByText(copy.phone.word.red)).toBeInTheDocument();
    expect(within(result).queryByText(copy.check.changed)).toBeNull();
    expect(within(result).queryByText(copy.phone.word.unknown)).toBeNull();
  });

  it("check_result_is_void_after_history_back_to_another_space", async () => {
    mockFetch(...siteRoutes(answerWith(redDecision)));
    // The app with a handle on the router's history (the phone's back button).
    let navigate: NavigateFunction = () => undefined;
    function History() {
      navigate = useNavigate();
      return null;
    }
    const client = makeQueryClient();
    client.setDefaultOptions({ queries: { retry: false } });
    render(
      <MemoryRouter initialEntries={["/sites/s1/check"]}>
        <AppProviders client={client}>
          <History />
          <AppRoutes />
        </AppProviders>
      </MemoryRouter>,
    );

    // Yard first, then another space, then plant room is checked.
    fireEvent.click(await screen.findByRole("button", { name: "Yard" }));
    fireEvent.click(await screen.findByRole("button", { name: copy.check.changeSpace }));
    const result = await checkSpace("Level 2 plant room", "Hot work");
    await waitFor(() => expect(within(result).getByText(copy.phone.word.red)).toBeInTheDocument());

    // Back twice: to the space list, then to the Yard's work types.
    await act(async () => navigate(-1));
    await act(async () => navigate(-1));
    expect(await screen.findByText("Yard")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Hot work" })).toBeInTheDocument();
    expect(screen.queryByText(copy.phone.word.red)).toBeNull();
    expect(screen.queryByRole("region", { name: "Level 2 plant room" })).toBeNull();
  });

  it("check_greys_after_reconnect_without_position", async () => {
    // The stream is held: the check is recorded before it opens.
    let openStream: () => void = () => undefined;
    const held = new Promise<Response>((resolve) => {
      openStream = () =>
        resolve(
          new Response(new ReadableStream<Uint8Array>(), {
            status: 200,
            headers: { "Content-Type": "text/event-stream" },
          }),
        );
    });
    mockFetch(
      (req) => (req.url.startsWith("/api/sites/s1/stream") ? held : undefined),
      ...siteRoutes(answerWith(redDecision)),
    );
    renderApp("/sites/s1/check");
    const result = await checkSpace("Level 2 plant room", "Hot work");
    await waitFor(() => expect(within(result).getByText(copy.decision.notCurrent)).toBeInTheDocument());
    expect(within(result).getByText(copy.phone.word.unknown)).toBeInTheDocument();

    // The stream opens without `from`: the server starts at its head, so
    // whatever happened since the check is never delivered.
    await act(async () => openStream());
    await waitFor(() => expect(screen.getByText(copy.live.live)).toBeInTheDocument());
    await waitFor(() => expect(within(result).getByText(copy.check.changed)).toBeInTheDocument());
    expect(within(result).getByText(copy.phone.word.unknown)).toBeInTheDocument();
    expect(within(result).queryByText(copy.phone.word.red)).toBeNull();
    expect(screen.getByRole("button", { name: copy.check.again })).toBeEnabled();
  });

  it("check_greys_until_first_frame_after_reopen", async () => {
    const server = streamServer();
    mockFetch(server.route, ...siteRoutes(answerWith(redDecision)));
    renderApp("/sites/s1/check");
    await waitFor(() => expect(server.conns).toHaveLength(1));
    // A position is known: an event before the check.
    server.conns[0]?.push(event(10, "permit_transitioned"));
    const result = await checkSpace("Level 2 plant room", "Hot work");
    await waitFor(() => expect(within(result).getByText(copy.phone.word.red)).toBeInTheDocument());

    // The connection drops; the reconnect resumes from 10 and has sent nothing yet.
    await act(async () => server.conns[0]?.end());
    await waitFor(() => expect(server.conns).toHaveLength(2), { timeout: 3000 });
    expect(server.conns[1]?.url).toBe("/api/sites/s1/stream?from=10");
    await waitFor(() => expect(screen.getByText(copy.live.live)).toBeInTheDocument());
    await waitFor(() => expect(within(result).getByText(copy.check.catchingUp)).toBeInTheDocument());
    expect(within(result).queryByText(copy.phone.word.red)).toBeNull();

    // The first frame (here a keep-alive: nothing was missed) restores the colour.
    await act(async () => server.conns[1]?.push(":\n\n"));
    await waitFor(() => expect(within(result).getByText(copy.phone.word.red)).toBeInTheDocument());
    expect(within(result).queryByText(copy.check.catchingUp)).toBeNull();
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
    expect(screen.queryByText(copy.phone.word.green)).toBeNull();

    fail = false;
    fireEvent.click(screen.getByRole("button", { name: copy.errors.retry }));
    const result = await screen.findByRole("region", { name: "Level 2 plant room" });
    await waitFor(() => expect(within(result).getByText(copy.phone.word.red)).toBeInTheDocument());
  });

  it("check_not_current_is_grey", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    mockFetch(...siteRoutes(answerWith({ ...redDecision, verdict: "green", reasons: [] })));
    renderApp("/sites/s1/check");

    const result = await checkSpace("Level 2 plant room", "Hot work");
    await waitFor(() => expect(within(result).getByText(copy.phone.word.green)).toBeInTheDocument());

    // No frame (not even a keep-alive) for over 20 s: the feed is not current.
    await act(() => vi.advanceTimersByTimeAsync(21_000));
    expect(within(result).getByText(copy.phone.word.unknown)).toBeInTheDocument();
    expect(within(result).queryByText(copy.phone.word.green)).toBeNull();
    expect(result.querySelector(".phone-verdict--green")).toBeNull();
    expect(within(result).getByText(copy.decision.notCurrent)).toBeInTheDocument();
    // When it was decided is still shown.
    expect(
      within(result).getByText(copy.answer.answeredBy(whenShort("2026-11-23T10:00:00Z"))),
    ).toBeInTheDocument();
  });

  it("check_greys_after_wall_clock_jump", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    mockFetch(...siteRoutes(answerWith({ ...redDecision, verdict: "green", reasons: [] })));
    renderApp("/sites/s1/check");
    const result = await checkSpace("Level 2 plant room", "Hot work");
    await waitFor(() => expect(within(result).getByText(copy.phone.word.green)).toBeInTheDocument());

    // The device slept 10 minutes: the clock jumped, no timer ran. Grey as
    // soon as the page is back, before any timer.
    vi.setSystemTime(Date.now() + 10 * 60_000);
    act(() => {
      document.dispatchEvent(new Event("visibilitychange"));
    });
    expect(within(result).getByText(copy.phone.word.unknown)).toBeInTheDocument();
    expect(within(result).queryByText(copy.phone.word.green)).toBeNull();
    expect(result.querySelector(".phone-verdict--green")).toBeNull();
  });

  it("phone_word_and_sentence", async () => {
    mockFetch(...siteRoutes(answerWith(redDecision)));
    renderApp("/sites/s1/check");
    const result = await checkSpace("Level 2 plant room", "Hot work");
    await waitFor(() => expect(within(result).getByText("No.")).toBeInTheDocument());
    expect(within(result).getByText("Hot work is not allowed here right now.")).toBeInTheDocument();
    expect(within(result).getByText(copy.phone.checking)).toBeInTheDocument();
    expect(within(result).getByText("Level 2")).toBeInTheDocument();
    expect(result.querySelector(".phone-verdict--red")).not.toBeNull();
    // The first reason, in plain words.
    expect(within(result).getAllByText(/Gas-line|gas-line|P-7/).length).toBeGreaterThan(0);
  });

  it("phone_sentence_for_green_and_conditional", async () => {
    let decision: unknown = conditionalDecision;
    mockFetch(
      ...siteRoutes((req) =>
        isCheck(req) ? recorded(req.body as Record<string, unknown>, decision) : undefined,
      ),
    );
    renderApp("/sites/s1/check");
    const result = await checkSpace("Level 2 plant room", "Hot work");
    await waitFor(() =>
      expect(within(result).getByText("Hot work is allowed here right now, with controls.")).toBeInTheDocument(),
    );
    expect(within(result).getByText("Yes, with controls.")).toBeInTheDocument();
    decision = { ...redDecision, verdict: "green", reasons: [] };
    fireEvent.click(screen.getByRole("button", { name: copy.check.again }));
    await waitFor(() =>
      expect(
        within(screen.getByRole("region", { name: "Level 2 plant room" })).getByText(
          "Hot work is allowed here right now.",
        ),
      ).toBeInTheDocument(),
    );
  });

  it("grey_block_when_changed_since", async () => {
    const stream = pushableStream();
    mockFetch(stream.route, ...siteRoutes(answerWith(redDecision)));
    renderApp("/sites/s1/check");
    const result = await checkSpace("Level 2 plant room", "Hot work");
    await waitFor(() => expect(within(result).getByText("No.")).toBeInTheDocument());
    expect(result.querySelector(".phone-verdict--unknown")).toBeNull();

    stream.push(event(12, "permit_transitioned"));
    await waitFor(() => expect(within(result).getByText(copy.phone.notCurrent)).toBeInTheDocument());
    expect(within(result).getByText(copy.check.changed)).toBeInTheDocument();
    expect(result.querySelector(".phone-verdict--unknown")).not.toBeNull();
    expect(result.querySelector(".phone-verdict--red")).toBeNull();
    expect(within(result).queryByText("No.")).toBeNull();
    expect(within(result).queryByText("Hot work is not allowed here right now.")).toBeNull();
  });

  it("why_details_list_every_reason", async () => {
    const two = {
      ...redDecision,
      reasons: [
        redDecision.reasons[0],
        { code: "matrix:forbidden", source: "core/matrix", message: "Hot work is never allowed near flammables.", related: [] },
      ],
    };
    mockFetch(...siteRoutes(answerWith(two)));
    renderApp("/sites/s1/check");
    const result = await checkSpace("Level 2 plant room", "Hot work");
    const why = await within(result).findByText(copy.phone.why);
    const details = why.closest("details");
    expect(details).not.toBeNull();
    const d = within(details as HTMLElement);
    expect(d.getByText("Gas-line work is active in this space.")).toBeInTheDocument();
    expect(d.getByText("Hot work is never allowed near flammables.")).toBeInTheDocument();
    expect(d.getByText("core/gas-line")).toBeInTheDocument();
    expect(d.getByText("core/matrix")).toBeInTheDocument();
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
