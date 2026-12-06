import { readFileSync } from "node:fs";
import { resolve } from "node:path";

import { act, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it } from "vitest";

import { TOKEN_KEY } from "../api/auth";
import type { Verdict } from "../api/queries";
import { PlanSheets } from "../map/PlanSheets";
import { spaces as planSpaces } from "../map/planFixture";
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

const model = {
  site: "s1",
  name: "Demo building",
  seq: 3,
  spaces: [
    { id: "L2", name: "Level 2", parent: null, level: true, tags: [], shape: box(0, 0, 4, 60, 30, 8) },
    { id: "L2-plant", name: "Level 2 plant room", parent: "L2", level: false, tags: [], shape: PLANT_SHAPE },
    { id: "L2-office", name: "Level 2 office", parent: "L2", level: false, tags: [], shape: OFFICE_SHAPE },
  ],
};

const catalog = {
  seq: 3,
  work_types: [{ id: "fm/electrical-work", name: "Electrical work" }],
  permit_types: [
    {
      id: "fm/electrical-work",
      work_type: "fm/electrical-work",
      max_duration_hours: 8,
      approvals: { request: ["requester"], approve: ["area-authority"], issue: ["issuer"] },
      isolation: "required",
    },
  ],
  controls: [],
  override: null,
};

const members = [
  { actor: "u-alice", name: "Alice", roles: ["requester"] },
  { actor: "u-ian", name: "Ian", roles: ["isolation-authority"] },
];

const ACTIONS = ["lock_point", "verify_isolation", "remove_isolation", "report_isolation_lost", "join_isolation", "issue"];
const statements = ACTIONS.map((action, i) => ({
  id: `${action}-stmt`,
  action,
  version: 1,
  text: `Statement text for ${action}.`,
  hash: String(i).repeat(64),
  pack: "fm",
}));

const isolations = {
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
    {
      id: "lv-board",
      name: "LV board 2",
      kind: "electrical",
      serves: ["L2-office"],
      points: [
        { id: "cb-2-4", name: "Breaker 2.4", space: "L2-office", method: "Open breaker, lock and tag" },
        { id: "cb-2-5", name: "Breaker 2.5", space: "L2-office", method: "Open breaker, lock and tag" },
      ],
      retired: false,
      held_by: ["C2"],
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
    {
      id: "C2",
      systems: ["lv-board"],
      state: "draft",
      points: [
        { system: "lv-board", point: "cb-2-4", locked_by: "u-ian", locked_at: "2026-11-23T08:30:00Z" },
        { system: "lv-board", point: "cb-2-5", locked_by: null, locked_at: null },
      ],
      joined: [],
      verified_by: null,
      verified_at: null,
      lost: null,
    },
  ],
};

function permitView(extra: Record<string, unknown> = {}) {
  return {
    id: "ELECTRICAL-1",
    permit_type: "fm/electrical-work",
    work_type: "fm/electrical-work",
    holder: "u-alice",
    state: "approved",
    approved: true,
    volume: OFFICE_SHAPE,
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
    ...extra,
  };
}

let roles: string[] = ["requester"];
/** What `GET /isolations` answers (tests change it). */
let isolationsAnswer: () => Response = () => json(200, isolations);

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

/** `isolations` with C1 reported lost. */
function withC1Lost() {
  return {
    ...isolations,
    certificates: isolations.certificates.map((c) =>
      c.id === "C1" ? { ...c, state: "lost", lost: { reason: "Valve tag missing", by: "u-alice", at: "2026-11-23T10:00:00Z" } } : c,
    ),
  };
}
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
    on("GET", "/api/sites/s1/isolations", () => isolationsAnswer()),
    on("GET", "/api/sites/s1/gas", () => json(200, { gases: [], spaces: [], tests: [], reports: [] })),
    on("GET", "/api/sites/s1/areas", () => json(200, [])),
    (req) => (req.url.startsWith("/api/sites/s1/verdict-map?") ? json(200, []) : undefined),
    on("GET", "/api/sites/s1/permits", () => json(200, [current])),
    on("GET", "/api/sites/s1/permits/ELECTRICAL-1", () => json(200, current)),
    (req) => (req.url.startsWith("/api/sites/s1/events?") ? json(200, log) : undefined),
    on("POST", "/api/auth/signing-ticket", () => json(201, { ticket: TICKET, expires_at: "2026-11-23T10:02:00Z" })),
  ];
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

beforeEach(() => {
  sessionStorage.setItem(TOKEN_KEY, "tok");
  roles = ["requester"];
  isolationsAnswer = () => json(200, isolations);
  current = permitView();
  log = [];
});

describe("isolations", () => {
  it("certificate_card_shows_who_locked_each_point", async () => {
    roles = ["isolation-authority"];
    const { seen } = mockFetch(
      on("POST", "/api/sites/s1/certificates/C2/locks", () =>
        json(201, recorded({ kind: "point_locked", by: "u-ian", certificate: "C2", system: "lv-board", point: "cb-2-5" })),
      ),
      ...siteRoutes(),
    );
    const user = userEvent.setup();
    renderApp("/sites/s1/isolations");
    const card = await screen.findByRole("region", { name: "Certificate C2" });
    // Everyone with a site role finds the screen in the sidebar.
    expect(screen.getByRole("link", { name: "Isolations" })).toHaveAttribute("href", "/sites/s1/isolations");
    const rows = within(card).getAllByRole("listitem");
    const locked = rows.find((r) => r.textContent?.includes("Breaker 2.4"));
    const open = rows.find((r) => r.textContent?.includes("Breaker 2.5"));
    expect(locked).toBeDefined();
    expect(open).toBeDefined();
    expect(await within(locked as HTMLElement).findByText(/Locked by/)).toBeInTheDocument();
    expect(within(locked as HTMLElement).getByText("Ian")).toBeInTheDocument();
    expect(within(open as HTMLElement).getByText("Not locked")).toBeInTheDocument();
    // The verified certificate names who verified it.
    const c1 = screen.getByRole("region", { name: "Certificate C1" });
    expect(within(c1).getByText(/Verified by/)).toBeInTheDocument();
    // An unlocked point of a draft has its own signed lock.
    await user.click(within(open as HTMLElement).getByRole("button", { name: "Lock Breaker 2.5" }));
    await signDialog(user);
    await waitFor(() => expect(posts(seen, "/api/sites/s1/certificates/C2/locks")).toHaveLength(1));
    expect(posts(seen, "/api/sites/s1/certificates/C2/locks")[0]?.body).toEqual({
      system: "lv-board",
      point: "cb-2-5",
      signing_ticket: TICKET,
      statement_hash: "0".repeat(64),
    });
  });

  it("report_lost_reachable_in_two_steps_from_check_here", async () => {
    const { seen } = mockFetch(
      on("POST", "/api/sites/s1/certificates/C1/lost", () =>
        json(201, recorded({ kind: "isolation_lost", certificate: "C1", reason: "Valve tag missing" })),
      ),
      ...siteRoutes(),
    );
    const user = userEvent.setup();
    renderApp("/sites/s1/check?space=L2-plant");
    // The chosen space lists the systems locked out in it.
    const here = await screen.findByRole("region", { name: "Locked out here" });
    expect(await within(here).findByText("Gas supply")).toBeInTheDocument();
    // Step 1: the report button.
    await user.click(within(here).getByRole("button", { name: "Report lost isolation C1" }));
    await user.type(within(here).getByLabelText("What did you find?"), "Valve tag missing");
    // Step 2: on to the signature.
    await user.click(within(here).getByRole("button", { name: "Continue to sign" }));
    expect(await screen.findByRole("dialog", { name: "Sign: report lost isolation" })).toBeInTheDocument();
    await signDialog(user);
    await waitFor(() => expect(posts(seen, "/api/sites/s1/certificates/C1/lost")).toHaveLength(1));
    expect(posts(seen, "/api/sites/s1/certificates/C1/lost")[0]?.body).toEqual({
      reason: "Valve tag missing",
      signing_ticket: TICKET,
      statement_hash: "3".repeat(64),
    });
  });

  it("sr_iso_008_issue_blocked_shows_missing_isolation", async () => {
    roles = ["requester", "issuer"];
    current = permitView({
      allowed_transitions: ["issue"],
      systems: [
        { system: "lv-board", need: "isolated", covered_by: "C3", joined: [], satisfied: false },
        { system: "gas-supply", need: "isolated", covered_by: "C1", joined: ["C1"], satisfied: true },
      ],
      can_join: ["C3"],
    });
    const { seen } = mockFetch(
      on("POST", "/api/sites/s1/permits/ELECTRICAL-1/isolations", () =>
        json(201, recorded({ kind: "isolation_joined", certificate: "C3", permit: "ELECTRICAL-1" })),
      ),
      ...siteRoutes(),
    );
    const user = userEvent.setup();
    renderApp("/sites/s1/permits/ELECTRICAL-1");
    const card = await screen.findByRole("region", { name: "Isolation" });
    const items = within(card).getAllByRole("listitem");
    const lv = items.find((i) => i.textContent?.includes("LV board 2"));
    const gas = items.find((i) => i.textContent?.includes("Gas supply"));
    expect(await within(lv as HTMLElement).findByText("Isolation missing")).toBeInTheDocument();
    expect(within(gas as HTMLElement).queryByText("Isolation missing")).toBeNull();
    expect(within(gas as HTMLElement).getByText(/Isolated under C1/)).toBeInTheDocument();
    // Issue says why the server will refuse it.
    const waiting = screen.getByRole("region", { name: "Waiting on" });
    expect(within(waiting).getByRole("button", { name: "Issue" })).toBeInTheDocument();
    expect(
      within(waiting).getByText("Issue is refused until every system the work needs isolated is under a verified isolation this permit has joined. Missing: LV board 2."),
    ).toBeInTheDocument();
    // Joining is one signed step from here.
    await user.click(within(card).getByRole("button", { name: "Join isolation C3" }));
    await signDialog(user);
    await waitFor(() => expect(posts(seen, "/api/sites/s1/permits/ELECTRICAL-1/isolations")).toHaveLength(1));
    expect(posts(seen, "/api/sites/s1/permits/ELECTRICAL-1/isolations")[0]?.body).toEqual({
      certificate: "C3",
      signing_ticket: TICKET,
      statement_hash: "4".repeat(64),
    });
  });

  it("create_permit_requires_isolated_system_when_type_requires", async () => {
    const { seen } = mockFetch(
      on("POST", "/api/sites/s1/permits", () =>
        json(201, recorded({ kind: "permit_created", permit: "ELECTRICAL-2", permit_type: "fm/electrical-work", holder: "u-alice", volume: OFFICE_SHAPE, window: { start: "", end: null } })),
      ),
      ...siteRoutes(),
    );
    const user = userEvent.setup();
    renderApp("/sites/s1/permits");
    await user.click(await screen.findByRole("button", { name: "New permit" }));
    const form = await screen.findByRole("form", { name: "New permit" });
    await user.selectOptions(await within(form).findByLabelText("Space"), "L2-office");
    await within(form).findByRole("group", { name: "Systems" });
    await user.click(within(form).getByRole("button", { name: "Create permit" }));
    expect(
      await within(form).findByText("This permit type needs at least one system isolated: the site's rule packs require it."),
    ).toBeInTheDocument();
    expect(posts(seen, "/api/sites/s1/permits")).toHaveLength(0);

    const systems = within(form).getByRole("group", { name: "Systems" });
    await user.selectOptions(within(systems).getByLabelText("LV board 2"), "isolated");
    await user.click(within(form).getByRole("button", { name: "Create permit" }));
    await waitFor(() => expect(posts(seen, "/api/sites/s1/permits")).toHaveLength(1));
    expect((posts(seen, "/api/sites/s1/permits")[0]?.body as { systems: unknown }).systems).toEqual([
      { system: "lv-board", need: "isolated" },
    ]);
  });

  it("systems_serving_volume_suggested_first", async () => {
    mockFetch(...siteRoutes());
    const user = userEvent.setup();
    renderApp("/sites/s1/permits");
    await user.click(await screen.findByRole("button", { name: "New permit" }));
    const form = await screen.findByRole("form", { name: "New permit" });
    const systems = await within(form).findByRole("group", { name: "Systems" });
    const names = () =>
      within(systems)
        .getAllByRole("combobox")
        .map((c) => form.querySelector(`label[for="${c.id}"]`)?.textContent);
    await waitFor(() => expect(names()).toEqual(["Gas supply", "LV board 2"]));
    await user.selectOptions(within(form).getByLabelText("Space"), "L2-office");
    await waitFor(() => expect(names()).toEqual(["LV board 2", "Gas supply"]));
    expect(within(systems).getByText("Serves the chosen space")).toBeInTheDocument();
  });

  it("locked_out_marking_is_not_a_verdict_colour", () => {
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
        lockedOut={new Set(["L2-plant"])}
      />,
    );
    const marks = container.querySelectorAll(".plan__lockout");
    expect(marks).toHaveLength(1);
    const mark = marks[0] as SVGGElement;
    expect(mark.getAttribute("aria-hidden")).toBe("true");
    expect(mark.dataset.space).toBe("L2-plant");
    // A padlock and a hatch: the hatch pattern is drawn in ink, never a verdict token.
    expect(mark.querySelector(".plan__padlock")).not.toBeNull();
    const fill = mark.querySelector(".plan__lockout-shape")?.getAttribute("fill") ?? "";
    const id = /^url\(#(.+)\)$/.exec(fill)?.[1] ?? "";
    expect(id).not.toBe("");
    const pattern = container.querySelector(`pattern[id="${id}"]`);
    expect(pattern).not.toBeNull();
    const verdictToken = /--(?:ok|ctl|no|emergency)(?:-bg)?\b/;
    expect(pattern?.outerHTML ?? "").not.toMatch(verdictToken);
    expect(pattern?.outerHTML ?? "").toContain("--ink-2");
    expect(mark.outerHTML).not.toMatch(verdictToken);
    // The room keeps its own verdict; the marking is on top of it, not instead.
    const room = screen.getByRole("button", { name: "Level 2 plant room, Allowed, locked out" });
    expect(room.getAttribute("class")).toContain("room--green");
    // The stylesheet's lockout rules use no verdict token either.
    const css = readFileSync(resolve(__dirname, "../theme.css"), "utf8");
    const rules = [...css.matchAll(/([^{}]*plan__lockout[^{}]*|[^{}]*plan__padlock[^{}]*|[^{}]*swatch--lockout[^{}]*)\{([^}]*)\}/g)];
    expect(rules.length).toBeGreaterThan(0);
    for (const r of rules) expect(r[2] ?? "").not.toMatch(verdictToken);
  });

  it("history_renders_isolation_events", async () => {
    const row = (seq: number, event: Record<string, unknown>) => ({
      seq,
      kind: event.kind,
      recorded_at: `2026-11-23T09:0${seq}:00Z`,
      hash: "h",
      event: { now: "2026-11-23T09:00:00Z", outcome: { result: "ok" }, rechecks: [], signature: null, ...event },
    });
    const cert = (joined: string[]) => ({
      id: "C1",
      systems: ["gas-supply"],
      points: [],
      state: "lost",
      joined,
      verified_by: "u-ian",
      verified_at: "2026-11-23T08:20:00Z",
    });
    log = [
      row(1, { kind: "isolation_joined", by: "u-alice", certificate: "C1", permit: "ELECTRICAL-1" }),
      row(2, { kind: "isolation_joined", by: "u-bob", certificate: "C1", permit: "GAS-1" }),
      row(3, {
        kind: "isolation_lost",
        by: "u-ian",
        certificate: "C1",
        reason: "Valve tag missing",
        effects: { certificates: [cert(["ELECTRICAL-1"])], packs: [] },
      }),
      row(4, { kind: "isolation_left", by: "u-alice", certificate: "C1", permit: "ELECTRICAL-1" }),
      row(5, { kind: "isolation_removed", by: "u-ian", certificate: "C9" }),
    ];
    mockFetch(...siteRoutes());
    renderApp("/sites/s1/permits/ELECTRICAL-1");
    const history = await screen.findByRole("region", { name: "History" });
    const items = await within(history).findAllByRole("listitem");
    expect(items.map((i) => i.querySelector(".history__what")?.textContent)).toEqual([
      "Left isolation C1",
      "Isolation C1 reported lost Reason: Valve tag missing",
      "Joined isolation C1",
    ]);
  });
  it("report_lost_outcome_stays_when_the_certificate_refetches_as_lost", async () => {
    const stream = liveStream();
    mockFetch(
      stream.route,
      on("POST", "/api/sites/s1/certificates/C1/lost", () =>
        json(201, recorded({ kind: "isolation_lost", certificate: "C1", reason: "Valve tag missing" })),
      ),
      ...siteRoutes(),
    );
    const user = userEvent.setup();
    renderApp("/sites/s1/check?space=L2-plant");
    const here = await screen.findByRole("region", { name: "Locked out here" });
    await user.click(await within(here).findByRole("button", { name: "Report lost isolation C1" }));
    await user.type(within(here).getByLabelText("What did you find?"), "Valve tag missing");
    await user.click(within(here).getByRole("button", { name: "Continue to sign" }));
    const dialog = await signDialog(user);
    expect(await within(dialog).findByRole("heading", { name: "Done" })).toBeInTheDocument();
    // The live feed says C1 is lost: the isolations refetch while the outcome is open.
    isolationsAnswer = () => json(200, withC1Lost());
    await act(async () => {
      stream.push(`id: 41\nevent: isolation_lost\ndata: ${JSON.stringify({ kind: "isolation_lost" })}\n\n`);
    });
    await waitFor(() => expect(screen.getAllByText(/C1 \(reported lost\)/).length).toBeGreaterThan(0));
    // The confirmation is still on screen, and closes normally.
    expect(screen.getByRole("dialog")).toBe(dialog);
    expect(within(dialog).getByRole("heading", { name: "Done" })).toBeInTheDocument();
    await user.click(within(dialog).getByRole("button", { name: "Close" }));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    // Its outcome stays under the list; no second report is offered for a lost isolation.
    const after = screen.getByRole("region", { name: "Locked out here" });
    expect(within(after).getByRole("heading", { name: "Done" })).toBeInTheDocument();
    expect(within(after).queryByRole("button", { name: "Report lost isolation C1" })).toBeNull();
  });

  it("report_lost_keeps_the_reason_when_signing_is_cancelled", async () => {
    mockFetch(...siteRoutes());
    const user = userEvent.setup();
    renderApp("/sites/s1/check?space=L2-plant");
    const here = await screen.findByRole("region", { name: "Locked out here" });
    await user.click(await within(here).findByRole("button", { name: "Report lost isolation C1" }));
    await user.type(within(here).getByLabelText("What did you find?"), "Valve tag missing");
    await user.click(within(here).getByRole("button", { name: "Continue to sign" }));
    const dialog = await screen.findByRole("dialog");
    await user.click(within(dialog).getByRole("button", { name: "Cancel" }));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(within(here).getByLabelText("What did you find?")).toHaveValue("Valve tag missing");
  });

  it("check_here_says_a_lost_isolation_is_lost", async () => {
    isolationsAnswer = () => json(200, withC1Lost());
    mockFetch(...siteRoutes());
    renderApp("/sites/s1/check?space=L2-plant");
    const here = await screen.findByRole("region", { name: "Locked out here" });
    expect(await within(here).findByText("Locked out under C1 (reported lost)")).toBeInTheDocument();
    expect(within(here).getByText(/^An isolation here was reported lost\./)).toBeInTheDocument();
    expect(within(here).queryByText("Locked out under C1")).toBeNull();
  });

  it("lost_isolation_named_on_permit_and_systems_list", async () => {
    isolationsAnswer = () => json(200, withC1Lost());
    current = permitView({
      systems: [{ system: "gas-supply", need: "live", covered_by: null, joined: [], satisfied: false }],
    });
    mockFetch(...siteRoutes());
    renderApp("/sites/s1/permits/ELECTRICAL-1");
    const card = await screen.findByRole("region", { name: "Isolation" });
    expect(await within(card).findByText("Locked out under C1 (reported lost)")).toBeInTheDocument();
  });

  it("isolations_screen_names_a_lost_holder", async () => {
    isolationsAnswer = () => json(200, withC1Lost());
    mockFetch(...siteRoutes());
    renderApp("/sites/s1/isolations");
    expect(await screen.findByText("Locked out under C1 (reported lost)")).toBeInTheDocument();
  });

  it("check_here_shows_a_failed_isolations_read", async () => {
    let fail = true;
    isolationsAnswer = () => (fail ? json(500, { error: "internal", message: "boom" }) : json(200, isolations));
    mockFetch(...siteRoutes());
    const user = userEvent.setup();
    renderApp("/sites/s1/check?space=L2-plant");
    const alert = await screen.findByRole("alert");
    expect(alert).toHaveTextContent("The server had a problem. Try again shortly.");
    expect(screen.queryByRole("region", { name: "Locked out here" })).toBeNull();
    fail = false;
    await user.click(within(alert).getByRole("button", { name: "Try again" }));
    expect(await screen.findByRole("region", { name: "Locked out here" })).toBeInTheDocument();
  });

  it("check_here_says_isolations_are_loading", async () => {
    mockFetch(
      (req) => (req.url === "/api/sites/s1/isolations" ? (new Promise<Response>(() => undefined) as unknown as Response) : undefined),
      ...siteRoutes(),
    );
    renderApp("/sites/s1/check?space=L2-plant");
    expect(await screen.findByText("Loading isolations…")).toBeInTheDocument();
  });

  it("map_shows_a_failed_isolations_read", async () => {
    isolationsAnswer = () => json(500, { error: "internal", message: "boom" });
    mockFetch(...siteRoutes());
    renderApp("/sites/s1/map");
    const alerts = await screen.findAllByRole("alert");
    expect(alerts.some((a) => a.textContent?.includes("Isolations could not be loaded"))).toBe(true);
  });

  it("space_list_says_locked_out", async () => {
    mockFetch(...siteRoutes());
    renderApp("/sites/s1/map");
    const list = await screen.findByRole("list", { name: "Spaces" });
    expect(await within(list).findByRole("button", { name: /Level 2 plant room.*Locked out/ })).toBeInTheDocument();
    expect(within(list).getByRole("button", { name: /^Level 2 office/ })).toBeInTheDocument();
    // The office's LV board is held by C2 too; Level 2 itself is not served.
    expect(within(list).getByRole("button", { name: /^Level 2 \(whole level\)/ }).textContent).not.toContain("Locked out");
  });

  it("permit_isolation_shows_a_failed_isolations_read", async () => {
    isolationsAnswer = () => json(500, { error: "internal", message: "boom" });
    current = permitView({
      systems: [{ system: "gas-supply", need: "isolated", covered_by: "C1", joined: [], satisfied: false }],
    });
    mockFetch(...siteRoutes());
    renderApp("/sites/s1/permits/ELECTRICAL-1");
    const card = await screen.findByRole("region", { name: "Isolation" });
    expect(await within(card).findByRole("alert")).toBeInTheDocument();
    expect(within(card).getByText("Isolation missing")).toBeInTheDocument();
    // No reason that depends on the certificates it could not read.
    expect(within(card).queryByText(/Join it to work under it/)).toBeNull();
  });
  it("check_here_shows_a_failed_refetch_when_old_data_shows_nothing_locked_out", async () => {
    const stream = liveStream();
    // Nothing held at first.
    const free = {
      systems: isolations.systems.map((x) => ({ ...x, held_by: [] })),
      certificates: [],
    };
    isolationsAnswer = () => json(200, free);
    const { seen } = mockFetch(stream.route, ...siteRoutes());
    renderApp("/sites/s1/check?space=L2-plant");
    const reads = () => seen.filter((r) => r.method === "GET" && r.url === "/api/sites/s1/isolations").length;
    await waitFor(() => expect(reads()).toBe(1));
    await waitFor(() => expect(screen.queryByText("Loading isolations…")).toBeNull());
    expect(screen.queryByRole("region", { name: "Locked out here" })).toBeNull();
    // A refetch fails: the old "nothing locked out" may be out of date, so it says so.
    isolationsAnswer = () => json(500, { error: "internal", message: "boom" });
    await act(async () => {
      stream.push(`id: 41\nevent: point_locked\ndata: ${JSON.stringify({ kind: "point_locked" })}\n\n`);
    });
    await waitFor(() => expect(reads()).toBeGreaterThan(1));
    const alerts = await screen.findAllByRole("alert");
    expect(alerts.some((a) => a.textContent?.includes("Isolations could not be loaded"))).toBe(true);
  });

  it("permit_isolation_says_joined_to_a_lost_isolation", async () => {
    isolationsAnswer = () => json(200, withC1Lost());
    current = permitView({
      systems: [{ system: "gas-supply", need: "isolated", covered_by: null, joined: ["C1"], satisfied: false }],
    });
    mockFetch(...siteRoutes());
    renderApp("/sites/s1/permits/ELECTRICAL-1");
    const card = await screen.findByRole("region", { name: "Isolation" });
    expect(
      await within(card).findByText("Joined to C1, reported lost. Leave it and join a fresh isolation."),
    ).toBeInTheDocument();
    expect(within(card).getByText("Isolation missing")).toBeInTheDocument();
  });

  it("override_says_the_isolation_gate_before_signing", async () => {
    roles = ["override-authority"];
    // An old view (a refetch may lag): the override is offered while an
    // isolated system is still missing; the gate line says it will be refused.
    current = permitView({
      state: "requested",
      can_override: true,
      systems: [{ system: "lv-board", need: "isolated", covered_by: "C3", joined: [], satisfied: false }],
    });
    mockFetch(...siteRoutes());
    renderApp("/sites/s1/permits/ELECTRICAL-1");
    expect(
      await screen.findByText(
        "Emergency override is refused until every system the work needs isolated is under a verified isolation this permit has joined. Missing: LV board 2.",
      ),
    ).toBeInTheDocument();
  });
});
