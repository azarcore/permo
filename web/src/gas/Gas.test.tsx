import { readFileSync } from "node:fs";
import { resolve } from "node:path";

import { act, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { TOKEN_KEY } from "../api/auth";
import type { Verdict } from "../api/queries";
import { PlanSheets } from "../map/PlanSheets";
import { spaces as planSpaces } from "../map/planFixture";
import { NOW_TICK_MS } from "../app/useNow";
import { whenShort } from "../permits/format";
import { json, mockFetch, on, renderApp, type Route, type SeenRequest } from "../test/harness";

const TICKET = "ticket-1";
const PASSWORD = "test-only password";

const box = (x0: number, y0: number, z0: number, x1: number, y1: number, z1: number) => ({
  type: "box",
  min: { x: x0, y: y0, z: z0 },
  max: { x: x1, y: y1, z: z1 },
});

const PLANT_SHAPE = box(0, 0, 4, 10, 10, 8);
const OFFICE_SHAPE = box(20, 0, 4, 40, 15, 8);
const STORE_SHAPE = box(45, 0, 4, 55, 10, 8);
/** A tank entry spanning the plant room and the office. */
const SPAN_SHAPE = box(5, 0, 4, 30, 10, 8);

const model = {
  site: "s1",
  name: "Demo building",
  seq: 3,
  spaces: [
    { id: "L2", name: "Level 2", parent: null, level: true, tags: [], shape: box(0, 0, 4, 60, 30, 8) },
    { id: "L2-plant", name: "Level 2 plant room", parent: "L2", level: false, tags: [], shape: PLANT_SHAPE },
    { id: "L2-office", name: "Level 2 office", parent: "L2", level: false, tags: [], shape: OFFICE_SHAPE },
    { id: "L2-store", name: "Level 2 store", parent: "L2", level: false, tags: [], shape: STORE_SHAPE },
  ],
};

const catalog = {
  seq: 3,
  work_types: [{ id: "fm/confined-space-entry", name: "Confined space entry" }],
  permit_types: [
    {
      id: "fm/confined-space-entry",
      work_type: "fm/confined-space-entry",
      max_duration_hours: 8,
      approvals: { request: ["requester"], approve: ["area-authority"], issue: ["issuer"] },
      isolation: "none",
      gas_test: "required",
    },
  ],
  controls: [{ kind: "gas-test", confirm_role: "gas-tester", valid_for_minutes: 120 }],
  override: { categories: ["rescue"], max_minutes: 60 },
};

const members = [
  { actor: "u-alice", name: "Alice", roles: ["requester"] },
  { actor: "u-gary", name: "Gary", roles: ["gas-tester"] },
];

const ACTIONS = ["record_gas_test", "report_gas", "issue"];
const statements = ACTIONS.map((action, i) => ({
  id: `${action}-stmt`,
  action,
  version: 1,
  text: `Statement text for ${action}.`,
  hash: String(i).repeat(64),
  pack: "fm",
}));

/** Far ahead of the test clock: still clear by the client's clock too. */
const UNTIL = "2099-11-23T12:00:00Z";

const gases = [
  {
    id: "o2",
    name: "Oxygen",
    unit: "% vol",
    low: { value: "19.5", inclusive: true },
    high: { value: "23.5", inclusive: true },
  },
  { id: "lel", name: "Flammable gas", unit: "% LEL", low: null, high: { value: "10", inclusive: false } },
  { id: "h2s", name: "Hydrogen sulphide", unit: "ppm", low: null, high: { value: "5", inclusive: false } },
  { id: "co", name: "Carbon monoxide", unit: "ppm", low: null, high: { value: "20", inclusive: false } },
];

const pack = { id: "fm", version: "0.4.0" };

const gasView = {
  gases,
  mark_floor: false,
  spaces: [
    { space: "L2-office", floor: false, state: "clear", until: UNTIL, since: null, sources: [], tags: [], latest_test: "GT-1" },
    {
      space: "L2-plant",
      floor: false,
      state: "unsafe",
      until: null,
      since: "2026-11-23T09:30:00Z",
      sources: ["GT-2"],
      tags: ["flammable-atmosphere"],
      latest_test: "GT-2",
    },
    { space: "L2-store", floor: false, state: "never_tested", until: null, since: null, sources: [], tags: [], latest_test: null },
  ],
  tests: [
    {
      id: "GT-1",
      space: "L2-office",
      readings: { o2: "20.9", lel: "0", h2s: "0", co: "0" },
      instrument: "Detector 7",
      tested_by: "u-gary",
      tested_at: "2026-11-23T10:00:00Z",
      pack,
      outcome: { result: "pass" },
      raised: [],
      valid_until: UNTIL,
    },
    {
      id: "GT-2",
      space: "L2-plant",
      readings: { o2: "20.9", lel: "14", h2s: "0", co: "0" },
      instrument: "Detector 7",
      tested_by: "u-gary",
      tested_at: "2026-11-23T09:30:00Z",
      pack,
      outcome: { result: "fail", failed: ["lel"] },
      raised: ["flammable-atmosphere"],
      valid_until: null,
    },
  ],
  reports: [],
};

function permitView(extra: Record<string, unknown> = {}) {
  return {
    id: "TANK-1",
    permit_type: "fm/confined-space-entry",
    work_type: "fm/confined-space-entry",
    holder: "u-alice",
    state: "approved",
    approved: true,
    volume: SPAN_SHAPE,
    window: { start: "2026-11-23T08:00:00Z", end: "2026-11-23T16:00:00Z" },
    controls: [],
    last_decision: null,
    override: null,
    pending_handover: null,
    allowed_transitions: [],
    can_override: false,
    blocked: [],
    can_confirm: [],
    systems: [],
    can_join: [],
    can_leave: [],
    override_blocked: null,
    ...extra,
  };
}

let roles: string[] = ["requester"];
let gasAnswer: () => Response = () => json(200, gasView);
let current: ReturnType<typeof permitView>;
let log: unknown[] = [];

function siteRoutes(): Route[] {
  return [
    on("GET", "/api/whoami", () => json(200, { actor: "u-alice", account: "acc-1" })),
    on("GET", "/api/sites", () => json(200, [{ site: "s1", roles_of_caller: roles }])),
    on("GET", "/api/sites/s1", () => json(200, { site: "s1", seq: 3, packs: [], roles_of_caller: roles })),
    on("GET", "/api/sites/s1/model", () => json(200, model)),
    on("GET", "/api/sites/s1/catalog", () => json(200, catalog)),
    on("GET", "/api/sites/s1/members", () => json(200, members)),
    on("GET", "/api/sites/s1/statements", () => json(200, statements)),
    on("GET", "/api/sites/s1/gas", () => gasAnswer()),
    on("GET", "/api/sites/s1/isolations", () => json(200, { systems: [], certificates: [] })),
    on("GET", "/api/sites/s1/areas", () => json(200, [])),
    (req) => (req.url.startsWith("/api/sites/s1/verdict-map?") ? json(200, []) : undefined),
    on("GET", "/api/sites/s1/permits", () => json(200, [current])),
    on("GET", "/api/sites/s1/permits/TANK-1", () => json(200, current)),
    (req) => (req.url.startsWith("/api/sites/s1/events?") ? json(200, log) : undefined),
    on("POST", "/api/auth/signing-ticket", () => json(201, { ticket: TICKET, expires_at: "2026-11-23T10:02:00Z" })),
  ];
}

/** A site stream the test pushes frames into. */
function liveStream() {
  const encoder = new TextEncoder();
  let push: (frame: string) => void = () => undefined;
  const route: Route = (req) => {
    if (!/^\/api\/sites\/s1\/stream(\?|$)/.test(req.url)) return undefined;
    const body = new ReadableStream<Uint8Array>({
      start(controller) {
        push = (frame) => controller.enqueue(encoder.encode(frame));
      },
    });
    return new Response(body, { status: 200, headers: { "Content-Type": "text/event-stream" } });
  };
  return { route, push: (frame: string) => push(frame) };
}

function recorded(event: Record<string, unknown>) {
  return {
    seq: 40,
    event: { now: "2026-11-23T10:00:00Z", by: "u-alice", outcome: { result: "ok" }, rechecks: [], signature: null, ...event },
  };
}

const posts = (seen: SeenRequest[], url: string) => seen.filter((r) => r.method === "POST" && r.url === url);

async function signDialog(user: ReturnType<typeof userEvent.setup>) {
  const dialog = await screen.findByRole("dialog");
  await user.click(await within(dialog).findByRole("checkbox", { name: "I have read this statement" }));
  await user.click(within(dialog).getByRole("button", { name: "Continue" }));
  await user.type(await within(dialog).findByLabelText("Your password"), PASSWORD);
  await user.click(within(dialog).getByRole("button", { name: "Sign" }));
  return dialog;
}

afterEach(() => {
  vi.useRealTimers();
});

beforeEach(() => {
  sessionStorage.setItem(TOKEN_KEY, "tok");
  roles = ["requester"];
  gasAnswer = () => json(200, gasView);
  current = permitView();
  log = [];
});

describe("gas tests", () => {
  it("sr_gas_012_issue_blocked_shows_uncovered_spaces", async () => {
    roles = ["requester", "issuer"];
    current = permitView({
      allowed_transitions: ["issue"],
      controls: [
        {
          kind: "gas-test",
          confirmed_by: null,
          valid_until: null,
          evidence: { covered: [{ space: "L2-office", test: "GT-1", until: UNTIL }], missing: ["L2-plant"], outside: false },
        },
      ],
    });
    mockFetch(...siteRoutes());
    renderApp("/sites/s1/permits/TANK-1");
    const controls = await screen.findByRole("region", { name: "Controls" });
    // Each covered space with its test and until when, and the missing ones.
    expect(
      await within(controls).findByText(`Level 2 office: clear until ${whenShort(UNTIL)} (GT-1)`),
    ).toBeInTheDocument();
    expect(within(controls).getByText("No passing gas test: Level 2 plant room")).toBeInTheDocument();
    // Issue says why the server will refuse it.
    const waiting = screen.getByRole("region", { name: "Waiting on" });
    expect(within(waiting).getByRole("button", { name: "Issue" })).toBeInTheDocument();
    expect(
      within(waiting).getByText(
        "Issue is refused until a passing gas test covers every space of the work. Not covered: Level 2 plant room.",
      ),
    ).toBeInTheDocument();
  });

  it("evidence_unknown_is_never_shown_as_covered", async () => {
    // An evidence-linked control whose evidence the server could not give:
    // it reads as unconfirmed, never as covered.
    current = permitView({
      controls: [{ kind: "gas-test", confirmed_by: null, valid_until: null, evidence: null }],
    });
    mockFetch(...siteRoutes());
    renderApp("/sites/s1/permits/TANK-1");
    const controls = await screen.findByRole("region", { name: "Controls" });
    expect(await within(controls).findByText("Not confirmed")).toBeInTheDocument();
    expect(within(controls).queryByText(/clear until/)).toBeNull();
  });

  it("test_form_flags_out_of_limit_readings", async () => {
    roles = ["gas-tester"];
    const { seen } = mockFetch(
      on("POST", "/api/sites/s1/gas-tests", () =>
        json(201, recorded({ kind: "gas_test_recorded", by: "u-gary", space: "L2-office", test: "GT-3" })),
      ),
      ...siteRoutes(),
    );
    const user = userEvent.setup();
    renderApp("/sites/s1/gas");
    const form = await screen.findByRole("form", { name: "Record gas test" });
    await user.selectOptions(within(form).getByLabelText("Space"), "L2-office");
    await user.type(within(form).getByLabelText("Instrument"), "Detector 7");
    await user.type(within(form).getByLabelText(/^Oxygen/), "20.9");
    await user.type(within(form).getByLabelText(/^Flammable gas/), "14");
    // Flagged before submitting: the LEL reading is out of its limit, oxygen is not.
    const flag = await within(form).findByText(/^Out of limit/);
    expect(flag).toHaveTextContent("below 10 % LEL");
    expect(within(form).getAllByText(/^Out of limit/)).toHaveLength(1);
    // The form still submits the reading: the server records a fail.
    await user.click(within(form).getByRole("button", { name: "Continue to sign" }));
    expect(await screen.findByRole("dialog", { name: "Sign: record gas test" })).toBeInTheDocument();
    await signDialog(user);
    await waitFor(() => expect(posts(seen, "/api/sites/s1/gas-tests")).toHaveLength(1));
    expect(posts(seen, "/api/sites/s1/gas-tests")[0]?.body).toEqual({
      space: "L2-office",
      instrument: "Detector 7",
      readings: { o2: "20.9", lel: "14" },
      signing_ticket: TICKET,
      statement_hash: "0".repeat(64),
    });
  });

  it("test_form_refuses_unparseable_reading", async () => {
    roles = ["gas-tester"];
    const { seen } = mockFetch(...siteRoutes());
    const user = userEvent.setup();
    renderApp("/sites/s1/gas");
    const form = await screen.findByRole("form", { name: "Record gas test" });
    await user.selectOptions(within(form).getByLabelText("Space"), "L2-office");
    await user.type(within(form).getByLabelText("Instrument"), "Detector 7");
    for (const bad of ["1e3", "-1", "1.2345", "abc"]) {
      const field = within(form).getByLabelText(/^Flammable gas/);
      await user.clear(field);
      await user.type(field, bad);
      await user.click(within(form).getByRole("button", { name: "Continue to sign" }));
      expect(await within(form).findByRole("alert")).toHaveTextContent(/Flammable gas/);
      expect(field).toHaveAttribute("aria-invalid", "true");
      expect(screen.queryByRole("dialog")).toBeNull();
    }
    expect(posts(seen, "/api/sites/s1/gas-tests")).toHaveLength(0);
    expect(seen.filter((r) => r.url === "/api/auth/signing-ticket")).toHaveLength(0);
  });

  it("gas_test_form_offers_floors_when_pack_marks_floors", async () => {
    roles = ["gas-tester"];
    // No floor marking: rooms only.
    const { seen } = mockFetch(
      on("POST", "/api/sites/s1/gas-tests", () =>
        json(201, recorded({ kind: "gas_test_recorded", by: "u-gary", space: "L2", test: "GT-3" })),
      ),
      ...siteRoutes(),
    );
    const user = userEvent.setup();
    const before = renderApp("/sites/s1/gas");
    let form = await screen.findByRole("form", { name: "Record gas test" });
    let space = within(form).getByLabelText("Space");
    expect(within(space).getByRole("option", { name: "Level 2 office" })).toBeInTheDocument();
    expect(within(space).queryByRole("option", { name: "Level 2" })).toBeNull();
    before.unmount();

    // The pack marks floors: the server lists the level as a floor, offered
    // with the floors, and its test is described.
    gasAnswer = () =>
      json(200, {
        ...gasView,
        mark_floor: true,
        spaces: [
          { space: "L2", floor: true, state: "never_tested", until: null, since: null, sources: [], tags: [], latest_test: null },
          ...gasView.spaces,
        ],
      });
    renderApp("/sites/s1/gas");
    form = await screen.findByRole("form", { name: "Record gas test" });
    space = within(form).getByLabelText("Space");
    const floors = within(space).getByRole("group", { name: "Floors (levels and the site)" });
    expect(within(floors).getByRole("option", { name: "Level 2" })).toBeInTheDocument();
    const rooms = within(space).getByRole("group", { name: "Rooms" });
    expect(within(rooms).getAllByRole("option").map((o) => o.textContent)).toEqual([
      "Level 2 office",
      "Level 2 plant room",
      "Level 2 store",
    ]);
    expect(within(form).queryByText(/clears the floor marking only/)).toBeNull();
    await user.selectOptions(space, "L2");
    expect(within(form).getByText(/clears the floor marking only/)).toBeInTheDocument();
    await user.type(within(form).getByLabelText("Instrument"), "Detector 7");
    await user.type(within(form).getByLabelText(/^Flammable gas/), "0");
    await user.click(within(form).getByRole("button", { name: "Continue to sign" }));
    await signDialog(user);
    await waitFor(() => expect(posts(seen, "/api/sites/s1/gas-tests")).toHaveLength(1));
    expect(posts(seen, "/api/sites/s1/gas-tests")[0]?.body).toMatchObject({ space: "L2", readings: { lel: "0" } });
  });

  it("gas_screen_shows_a_floor_marking", async () => {
    // A floor-wide report marked the level itself: listed as its floor marking,
    // and testable even after a pack without mark_floor (so it can always be cleared).
    gasAnswer = () =>
      json(200, {
        ...gasView,
        spaces: [
          {
            space: "L2",
            floor: true,
            state: "unsafe",
            until: null,
            since: "2026-11-23T09:30:00Z",
            sources: ["GR-1"],
            tags: ["toxic-atmosphere"],
            latest_test: null,
          },
          ...gasView.spaces,
        ],
        reports: [
          {
            id: "GR-1",
            space: "L2",
            gases: ["h2s"],
            note: "Smell of rotten eggs",
            reported_by: "u-alice",
            reported_at: "2026-11-23T09:30:00Z",
            leaves: ["L2-office", "L2-plant", "L2-store"],
            raised: ["toxic-atmosphere"],
          },
        ],
      });
    roles = ["gas-tester"];
    mockFetch(...siteRoutes());
    renderApp("/sites/s1/gas");
    const list = await screen.findByRole("region", { name: "Spaces" });
    const level = within(list).getByText("Floor marking").closest("li") as HTMLElement;
    expect(within(level).getByText("Level 2", { exact: false })).toBeInTheDocument();
    expect(within(level).getByText("Unsafe air: Hydrogen sulphide")).toBeInTheDocument();
    expect(within(level).getByText(/clears the floor marking only/)).toBeInTheDocument();
    const form = screen.getByRole("form", { name: "Record gas test" });
    const floors = within(within(form).getByLabelText("Space")).getByRole("group", { name: "Floors (levels and the site)" });
    expect(within(floors).getByRole("option", { name: "Level 2" })).toBeInTheDocument();
  });

  it("check_here_shows_the_floor_marking_above_a_room", async () => {
    gasAnswer = () =>
      json(200, {
        ...gasView,
        spaces: [
          {
            space: "L2",
            floor: true,
            state: "unsafe",
            until: null,
            since: "2026-11-23T09:30:00Z",
            sources: ["GR-1"],
            tags: ["toxic-atmosphere"],
            latest_test: null,
          },
          ...gasView.spaces,
        ],
        reports: [
          {
            id: "GR-1",
            space: "L2",
            gases: ["h2s"],
            note: "",
            reported_by: "u-alice",
            reported_at: "2026-11-23T09:30:00Z",
            leaves: ["L2-office", "L2-plant", "L2-store"],
            raised: ["toxic-atmosphere"],
          },
        ],
      });
    mockFetch(...siteRoutes());
    renderApp("/sites/s1/check?space=L2-office");
    const here = await screen.findByRole("region", { name: "Air here" });
    expect(await within(here).findByText("Level 2 · Floor marking")).toBeInTheDocument();
    expect(within(here).getByText("Unsafe air: Hydrogen sulphide")).toBeInTheDocument();
    expect(within(here).getByText(`Clear until ${whenShort(UNTIL)}`)).toBeInTheDocument();
  });

  it("record_gas_test_shown_to_gas_testers_only_report_to_everyone", async () => {
    mockFetch(...siteRoutes());
    renderApp("/sites/s1/gas");
    expect(await screen.findByRole("form", { name: "Report gas" })).toBeInTheDocument();
    expect(screen.queryByRole("form", { name: "Record gas test" })).toBeNull();
    // Everyone with a site role finds the screen in the sidebar.
    expect(screen.getByRole("link", { name: "Gas tests" })).toHaveAttribute("href", "/sites/s1/gas");
    // Every leaf space with its air, the tests and the limits.
    const list = screen.getByRole("region", { name: "Spaces" });
    expect(within(list).getByText("Level 2 plant room")).toBeInTheDocument();
    expect(within(list).getByText(`Clear until ${whenShort(UNTIL)}`)).toBeInTheDocument();
    expect(within(list).getByText("Never tested")).toBeInTheDocument();
  });

  it("report_gas_reachable_in_two_steps_from_check_here", async () => {
    const { seen } = mockFetch(
      on("POST", "/api/sites/s1/gas-reports", () =>
        json(201, recorded({ kind: "gas_reported", space: "L2-office", gases: ["lel"], note: "Smell of gas", report: "GR-1" })),
      ),
      ...siteRoutes(),
    );
    const user = userEvent.setup();
    renderApp("/sites/s1/check?space=L2-office");
    const here = await screen.findByRole("region", { name: "Air here" });
    // Step 1: the report button.
    await user.click(await within(here).findByRole("button", { name: "Report gas" }));
    await user.click(within(here).getByRole("checkbox", { name: "Flammable gas" }));
    await user.type(within(here).getByLabelText("What did you notice?"), "Smell of gas");
    // Step 2: on to the signature.
    await user.click(within(here).getByRole("button", { name: "Continue to sign" }));
    expect(await screen.findByRole("dialog", { name: "Sign: report gas" })).toBeInTheDocument();
    await signDialog(user);
    await waitFor(() => expect(posts(seen, "/api/sites/s1/gas-reports")).toHaveLength(1));
    expect(posts(seen, "/api/sites/s1/gas-reports")[0]?.body).toEqual({
      space: "L2-office",
      gases: ["lel"],
      note: "Smell of gas",
      signing_ticket: TICKET,
      statement_hash: "1".repeat(64),
    });
  });

  it("report_gas_outcome_stays_when_the_space_refetches_as_unsafe", async () => {
    const stream = liveStream();
    mockFetch(
      stream.route,
      on("POST", "/api/sites/s1/gas-reports", () =>
        json(201, recorded({ kind: "gas_reported", space: "L2-office", gases: ["lel"], note: "Smell", report: "GR-1" })),
      ),
      ...siteRoutes(),
    );
    const user = userEvent.setup();
    renderApp("/sites/s1/check?space=L2-office");
    const here = await screen.findByRole("region", { name: "Air here" });
    await user.click(await within(here).findByRole("button", { name: "Report gas" }));
    await user.click(within(here).getByRole("checkbox", { name: "Flammable gas" }));
    await user.type(within(here).getByLabelText("What did you notice?"), "Smell");
    await user.click(within(here).getByRole("button", { name: "Continue to sign" }));
    const dialog = await signDialog(user);
    expect(await within(dialog).findByRole("heading", { name: "Done" })).toBeInTheDocument();
    // The live feed says the office is unsafe now: the gas view refetches while the outcome is open.
    gasAnswer = () =>
      json(200, {
        ...gasView,
        spaces: gasView.spaces.map((s) =>
          s.space === "L2-office"
            ? { ...s, state: "unsafe", until: null, since: "2026-11-23T10:00:00Z", sources: ["GR-1"], tags: ["flammable-atmosphere"] }
            : s,
        ),
        reports: [
          {
            id: "GR-1",
            space: "L2-office",
            gases: ["lel"],
            note: "Smell",
            reported_by: "u-alice",
            reported_at: "2026-11-23T10:00:00Z",
            leaves: ["L2-office"],
            raised: ["flammable-atmosphere"],
          },
        ],
      });
    await act(async () => {
      stream.push(`id: 41\nevent: gas_reported\ndata: ${JSON.stringify({ kind: "gas_reported" })}\n\n`);
    });
    await waitFor(() => expect(within(here).getByText(/^Unsafe air/)).toBeInTheDocument());
    expect(screen.getByRole("dialog")).toBe(dialog);
    expect(within(dialog).getByRole("heading", { name: "Done" })).toBeInTheDocument();
    await user.click(within(dialog).getByRole("button", { name: "Close" }));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(within(screen.getByRole("region", { name: "Air here" })).getByRole("heading", { name: "Done" })).toBeInTheDocument();
  });

  it("check_here_shows_space_atmosphere", async () => {
    const checks: Route = (req) =>
      req.method === "POST" && req.url === "/api/sites/s1/checks"
        ? json(201, {
            seq: 11,
            event: {
              kind: "check_recorded",
              by: "u-alice",
              work_type: "fm/confined-space-entry",
              volume: PLANT_SHAPE,
              window: { start: "2026-11-23T10:00:00Z", end: null },
              now: "2026-11-23T10:00:00Z",
              decision: {
                verdict: "red",
                controls: [],
                reasons: [
                  {
                    code: "atmosphere-unsafe:flammable-atmosphere:L2-plant",
                    source: "gas-tests",
                    message: "Flammable gas 14 % LEL in Level 2 plant room (test GT-2)",
                    related: [],
                  },
                ],
                evaluated_at: "2026-11-23T10:00:00Z",
                packs: [],
              },
            },
          })
        : undefined;
    mockFetch(checks, ...siteRoutes());
    const user = userEvent.setup();

    // Unsafe: the gases that made it so.
    const plant = renderApp("/sites/s1/check?space=L2-plant");
    let here = await screen.findByRole("region", { name: "Air here" });
    expect(await within(here).findByText("Unsafe air: Flammable gas")).toBeInTheDocument();
    // The verdict comes first; the air card follows it.
    await user.click(screen.getByRole("button", { name: "Confined space entry" }));
    const result = await screen.findByRole("region", { name: "Level 2 plant room" });
    const verdict = await within(result).findByText("No.");
    here = screen.getByRole("region", { name: "Air here" });
    expect(verdict.compareDocumentPosition(here) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
    plant.unmount();

    // Clear until a time.
    const office = renderApp("/sites/s1/check?space=L2-office");
    here = await screen.findByRole("region", { name: "Air here" });
    expect(await within(here).findByText(`Clear until ${whenShort(UNTIL)}`)).toBeInTheDocument();
    office.unmount();

    // Never tested.
    renderApp("/sites/s1/check?space=L2-store");
    here = await screen.findByRole("region", { name: "Air here" });
    expect(await within(here).findByText("Never tested")).toBeInTheDocument();
  });

  it("clear_turns_expired_by_the_client_clock", async () => {
    // The server said clear until a minute from now; no event comes when
    // that passes, so the client's clock decides, re-read on a timer.
    vi.useFakeTimers({ shouldAdvanceTime: true });
    const soon = new Date(Date.now() + 60_000).toISOString();
    const office = { space: "L2-office", floor: false, state: "clear", until: soon, since: null, sources: [], tags: [], latest_test: "GT-1" };
    gasAnswer = () => json(200, { ...gasView, spaces: [office] });
    mockFetch(...siteRoutes());
    renderApp("/sites/s1/check?space=L2-office");
    const here = await screen.findByRole("region", { name: "Air here" });
    expect(await within(here).findByText(`Clear until ${whenShort(soon)}`)).toBeInTheDocument();
    act(() => {
      vi.advanceTimersByTime(60_000 + NOW_TICK_MS);
    });
    expect(within(here).getByText(`Test expired at ${whenShort(soon)}`)).toBeInTheDocument();
    expect(within(here).queryByText(/^Clear until/)).toBeNull();
  });

  it("permit_evidence_run_out_is_not_covered", async () => {
    // Covered when the server answered, run out by the client's clock.
    roles = ["requester", "issuer"];
    const past = "2026-11-23T09:00:00Z";
    current = permitView({
      allowed_transitions: ["issue"],
      controls: [
        {
          kind: "gas-test",
          confirmed_by: "u-gary",
          valid_until: past,
          evidence: { covered: [{ space: "L2-office", test: "GT-1", until: past }], missing: [], outside: false },
        },
      ],
    });
    mockFetch(...siteRoutes());
    renderApp("/sites/s1/permits/TANK-1");
    const controls = await screen.findByRole("region", { name: "Controls" });
    expect(await within(controls).findByText("No passing gas test: Level 2 office")).toBeInTheDocument();
    expect(within(controls).queryByText(/clear until/)).toBeNull();
    const waiting = screen.getByRole("region", { name: "Waiting on" });
    expect(
      within(waiting).getByText(
        "Issue is refused until a passing gas test covers every space of the work. Not covered: Level 2 office.",
      ),
    ).toBeInTheDocument();
  });

  it("work_outside_the_rooms_is_said_plainly", async () => {
    roles = ["requester", "issuer"];
    current = permitView({
      allowed_transitions: ["issue"],
      controls: [
        {
          kind: "gas-test",
          confirmed_by: null,
          valid_until: null,
          evidence: {
            covered: [{ space: "L2-office", test: "GT-1", until: UNTIL }],
            missing: [],
            outside: true,
          },
        },
      ],
    });
    mockFetch(...siteRoutes());
    renderApp("/sites/s1/permits/TANK-1");
    const controls = await screen.findByRole("region", { name: "Controls" });
    expect(
      await within(controls).findByText("Part of the work is outside the mapped rooms: no gas test can cover it."),
    ).toBeInTheDocument();
    const waiting = screen.getByRole("region", { name: "Waiting on" });
    expect(
      within(waiting).getByText(
        "Issue is refused: part of the work is outside the mapped rooms, where no gas test can cover it. Cancel this permit and create it again, drawn inside the rooms.",
      ),
    ).toBeInTheDocument();
    // The reserved id is never shown.
    expect(screen.queryByText(/outside:mapped-rooms/)).toBeNull();
  });

  it("check_here_shows_a_failed_gas_read", async () => {
    let fail = true;
    gasAnswer = () => (fail ? json(500, { error: "internal", message: "boom" }) : json(200, gasView));
    mockFetch(...siteRoutes());
    const user = userEvent.setup();
    renderApp("/sites/s1/check?space=L2-plant");
    const alerts = await screen.findAllByRole("alert");
    const alert = alerts.find((a) => a.textContent?.includes("Gas tests could not be loaded"));
    expect(alert).toBeDefined();
    // Never "clear" or "never tested" from no data.
    expect(screen.queryByText("Never tested")).toBeNull();
    fail = false;
    await user.click(within(alert as HTMLElement).getByRole("button", { name: "Try again" }));
    const here = await screen.findByRole("region", { name: "Air here" });
    expect(await within(here).findByText("Unsafe air: Flammable gas")).toBeInTheDocument();
  });

  it("unsafe_marking_is_not_a_verdict_colour", () => {
    const verdicts = new Map<string, Verdict>([
      ["L2-plant", "green"],
      ["L2-office", "red"],
    ]);
    const { container } = render(
      <PlanSheets
        spaces={planSpaces}
        level={null}
        verdicts={verdicts}
        current
        selected={null}
        onSelect={() => {}}
        permits={[]}
        areas={[]}
        unsafeAir={new Set(["L2-plant"])}
      />,
    );
    const marks = container.querySelectorAll(".plan__unsafe");
    expect(marks).toHaveLength(1);
    const mark = marks[0] as SVGGElement;
    expect(mark.getAttribute("aria-hidden")).toBe("true");
    expect(mark.dataset.space).toBe("L2-plant");
    // A gas symbol and a wavy pattern drawn in ink, never a verdict token.
    expect(mark.querySelector(".plan__gas")).not.toBeNull();
    const fill = mark.querySelector(".plan__unsafe-shape")?.getAttribute("fill") ?? "";
    const id = /^url\(#(.+)\)$/.exec(fill)?.[1] ?? "";
    expect(id).not.toBe("");
    const pattern = container.querySelector(`pattern[id="${id}"]`);
    expect(pattern).not.toBeNull();
    const verdictToken = /--(?:ok|ctl|no|emergency)(?:-bg)?\b/;
    expect(pattern?.outerHTML ?? "").not.toMatch(verdictToken);
    expect(pattern?.outerHTML ?? "").toContain("--ink-2");
    expect(mark.outerHTML).not.toMatch(verdictToken);
    // The room keeps its own verdict; the marking is on top of it, not instead.
    const room = screen.getByRole("button", { name: "Level 2 plant room, Allowed, unsafe air" });
    expect(room.getAttribute("class")).toContain("room--green");
    // Behind a "Show unsafe air" toggle that is on by default.
    expect(screen.getByRole("checkbox", { name: /Show unsafe air/ })).toBeChecked();
    // The stylesheet's rules use no verdict token either.
    const css = readFileSync(resolve(__dirname, "../theme.css"), "utf8");
    const rules = [...css.matchAll(/([^{}]*plan__unsafe[^{}]*|[^{}]*plan__gas[^{}]*|[^{}]*swatch--unsafe[^{}]*)\{([^}]*)\}/g)];
    expect(rules.length).toBeGreaterThan(0);
    for (const r of rules) expect(r[2] ?? "").not.toMatch(verdictToken);
  });

  it("space_list_says_unsafe_air", async () => {
    mockFetch(...siteRoutes());
    renderApp("/sites/s1/map");
    const list = await screen.findByRole("list", { name: "Spaces" });
    expect(await within(list).findByRole("button", { name: /Level 2 plant room.*Unsafe air/ })).toBeInTheDocument();
    expect(within(list).getByRole("button", { name: /^Level 2 office/ }).textContent).not.toContain("Unsafe air");
  });

  it("map_shows_a_failed_gas_read", async () => {
    gasAnswer = () => json(500, { error: "internal", message: "boom" });
    mockFetch(...siteRoutes());
    renderApp("/sites/s1/map");
    const alerts = await screen.findAllByRole("alert");
    expect(alerts.some((a) => a.textContent?.includes("Gas tests could not be loaded"))).toBe(true);
  });

  it("history_renders_gas_events", async () => {
    const row = (seq: number, event: Record<string, unknown>) => ({
      seq,
      kind: event.kind,
      recorded_at: `2026-11-23T09:0${seq}:00Z`,
      hash: "h",
      event: { now: "2026-11-23T09:00:00Z", outcome: { result: "ok" }, rechecks: [], signature: null, ...event },
    });
    const recheck = { activity: "TANK-1", decision: { verdict: "red", controls: [], reasons: [], evaluated_at: "", packs: [] } };
    log = [
      // Another space's test, not touching the permit: not listed.
      row(1, { kind: "gas_test_recorded", by: "u-gary", space: "L2-store", readings: {}, instrument: "D7", test: "GT-1" }),
      // A failed test re-checks the permit.
      row(2, {
        kind: "gas_test_recorded",
        by: "u-gary",
        space: "L2-plant",
        readings: { lel: "14" },
        instrument: "D7",
        test: "GT-2",
        rechecks: [recheck],
        effects: { gas_tests: [{ id: "GT-2", outcome: { name: "fail", failed: ["lel"] } }], packs: [] },
      }),
      // A report that suspends it (named in the effects only).
      row(3, {
        kind: "gas_reported",
        by: "u-alice",
        space: "L2",
        gases: ["lel"],
        note: "Smell",
        report: "GR-1",
        effects: { permits: [{ id: "TANK-1" }], packs: [] },
      }),
    ];
    mockFetch(...siteRoutes());
    renderApp("/sites/s1/permits/TANK-1");
    const history = await screen.findByRole("region", { name: "History" });
    const whats = () =>
      within(history)
        .queryAllByRole("listitem")
        .map((i) => i.querySelector(".history__what")?.textContent);
    await waitFor(() =>
      expect(whats()).toEqual(["Gas reported in Level 2 (GR-1)", "Gas test GT-2 of Level 2 plant room: fail"]),
    );
    expect(within(history).getAllByRole("listitem")[0]).toHaveTextContent("by Alice");
  });

  it("override_hidden_reason_names_gas", async () => {
    roles = ["override-authority"];
    current = permitView({
      state: "approved",
      can_override: false,
      override_blocked: "No passing gas test covers Level 2 plant room",
    });
    mockFetch(...siteRoutes());
    renderApp("/sites/s1/permits/TANK-1");
    expect(
      await screen.findByText("Emergency override is refused: No passing gas test covers Level 2 plant room."),
    ).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: /Emergency override/ })).toBeNull();
  });
});
