import {
  act,
  fireEvent,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { TOKEN_KEY } from "../api/auth";
import { copy, PERMIT_STATES, stateName } from "../copy";
import { answerFor } from "../help/articles";
import {
  json,
  mockFetch,
  on,
  renderApp,
  type Route,
  type SeenRequest,
} from "../test/harness";

const TICKET = "ticket-1";
const PASSWORD = "test-only password";

const box = (
  x0: number,
  y0: number,
  z0: number,
  x1: number,
  y1: number,
  z1: number,
) => ({
  type: "box",
  min: { x: x0, y: y0, z: z0 },
  max: { x: x1, y: y1, z: z1 },
});

const PLANT_SHAPE = box(0, 0, 4, 10, 10, 8);

const model = {
  site: "s1",
  name: "Demo building",
  seq: 3,
  spaces: [
    {
      id: "L2",
      name: "Level 2",
      parent: null,
      level: true,
      tags: [],
      shape: box(0, 0, 4, 60, 30, 8),
    },
    {
      id: "L2-plant",
      name: "Level 2 plant room",
      parent: "L2",
      level: false,
      tags: [],
      shape: PLANT_SHAPE,
    },
  ],
};

const catalog = {
  seq: 3,
  work_types: [{ id: "core/hot-work", name: "Hot work" }],
  permit_types: [
    {
      id: "core/hot-work",
      work_type: "core/hot-work",
      max_duration_hours: 8,
      approvals: {
        request: ["requester"],
        approve: ["area-authority"],
        issue: ["issuer"],
      },
    },
  ],
  controls: [
    { kind: "fire-watch", confirm_role: "fire-watch", valid_for_minutes: 60 },
  ],
  override: null,
};

const members = [
  { actor: "u-alice", name: "Alice", roles: ["requester"] },
  { actor: "u-bob", name: "Bob", roles: ["area-authority"] },
  {
    actor: "0f3c9a7e-55aa-4b1e-9d1c-123456789abc",
    name: null,
    roles: ["issuer"],
  },
];

const statement = (action: string, hash: string) => ({
  id: `${action}-stmt`,
  action,
  version: 1,
  text: `Statement text for ${action}.`,
  hash,
  pack: "core",
});
const HASH = {
  approve: "a".repeat(64),
  suspend: "b".repeat(64),
  handover: "c".repeat(64),
  confirm_control: "d".repeat(64),
};
const statements = Object.entries(HASH).map(([action, hash]) =>
  statement(action, hash),
);

function permitView(extra: Record<string, unknown> = {}) {
  return {
    id: "HOT-1",
    permit_type: "core/hot-work",
    work_type: "core/hot-work",
    holder: "u-alice",
    state: "requested",
    approved: false,
    volume: PLANT_SHAPE,
    window: { start: "2026-11-23T08:00:00Z", end: "2026-11-23T16:00:00Z" },
    controls: [],
    last_decision: null,
    override: null,
    pending_handover: null,
    allowed_transitions: [],
    can_override: false,
    blocked: [],
    can_confirm: [],
    ...extra,
  };
}

/** The permit the fake server answers with (tests change it). */
let current: ReturnType<typeof permitView>;
/** The site's head seq (`GET /api/sites/s1`). */
let siteSeq = 3;
/** The verdict map the fake server answers with (`GET /verdict-map`). */
let verdictMapRows: { space: string; decision: unknown }[] = [];

function siteRoutes(): Route[] {
  return [
    on("GET", "/api/whoami", () =>
      json(200, { actor: "u-alice", account: "acc-1" }),
    ),
    on("GET", "/api/sites", () =>
      json(200, [{ site: "s1", roles_of_caller: ["requester"] }]),
    ),
    on("GET", "/api/sites/s1", () =>
      json(200, {
        site: "s1",
        seq: siteSeq,
        packs: [],
        roles_of_caller: ["requester"],
      }),
    ),
    on("GET", "/api/sites/s1/model", () => json(200, model)),
    on("GET", "/api/sites/s1/catalog", () => json(200, catalog)),
    on("GET", "/api/sites/s1/members", () => json(200, members)),
    on("GET", "/api/sites/s1/statements", () => json(200, statements)),
    (req) =>
      req.url.startsWith("/api/sites/s1/verdict-map?")
        ? json(200, verdictMapRows)
        : undefined,
    on("GET", "/api/sites/s1/permits", () => json(200, [current])),
    on("GET", "/api/sites/s1/permits/HOT-1", () => json(200, current)),
    (req) =>
      req.url.startsWith("/api/sites/s1/events?") ? json(200, []) : undefined,
    on("POST", "/api/auth/signing-ticket", () =>
      json(201, { ticket: TICKET, expires_at: "2026-11-23T10:02:00Z" }),
    ),
  ];
}

function recorded(event: Record<string, unknown>) {
  return {
    seq: 40,
    event: { now: "2026-11-23T10:00:00Z", by: "u-alice", ...event },
  };
}

function transitioned(transition: unknown, outcome: unknown) {
  return recorded({
    kind: "permit_transitioned",
    permit: "HOT-1",
    transition,
    outcome,
    decision: null,
    rechecks: [],
    signature: null,
  });
}

async function signDialog(user: ReturnType<typeof userEvent.setup>) {
  const dialog = await screen.findByRole("dialog");
  await user.click(
    await within(dialog).findByRole("checkbox", {
      name: "I have read this statement",
    }),
  );
  await user.click(within(dialog).getByRole("button", { name: "Continue" }));
  await user.type(
    await within(dialog).findByLabelText("Your password"),
    PASSWORD,
  );
  await user.click(within(dialog).getByRole("button", { name: "Sign" }));
  return dialog;
}

const posts = (seen: SeenRequest[], url: string) =>
  seen.filter((r) => r.method === "POST" && r.url === url);
const permitGets = (seen: SeenRequest[]) =>
  seen.filter(
    (r) => r.method === "GET" && r.url === "/api/sites/s1/permits/HOT-1",
  );

/** The permit's title, an h2 beside the queue. */
function openDetailHeading() {
  return screen.findByRole("heading", { level: 2, name: /hot work/i });
}

/** A phone-sized window (under 768 px). */
function phone() {
  vi.stubGlobal(
    "matchMedia",
    vi.fn((query: string) => ({
      matches: query === "(max-width: 767px)",
      media: query,
      addEventListener: () => undefined,
      removeEventListener: () => undefined,
    })),
  );
}

async function openDetail() {
  renderApp("/sites/s1/permits/HOT-1");
  // Beside the queue the permit's title is an h2 under the "Permits" h1.
  return openDetailHeading();
}

afterEach(() => {
  vi.useRealTimers();
});

const greenDecision = {
  verdict: "green",
  controls: [],
  reasons: [],
  evaluated_at: "2026-11-23T09:00:00Z",
  packs: [],
};

beforeEach(() => {
  siteSeq = 3;
  verdictMapRows = [];
  sessionStorage.setItem(TOKEN_KEY, "tok");
  current = permitView();
});

describe("permits", () => {
  it("permit_states_have_labels", () => {
    // Every state of permo_events::state_name (dto.rs).
    expect([...PERMIT_STATES].sort()).toEqual(
      [
        "draft",
        "requested",
        "approved",
        "approved_blocked",
        "active",
        "active_overridden",
        "suspended",
        "suspended_system",
        "awaiting_close",
        "expired",
        "closed",
        "rejected",
        "cancelled",
      ].sort(),
    );
    const labels = PERMIT_STATES.map(stateName);
    for (const [i, label] of labels.entries()) {
      expect(label).not.toBe(PERMIT_STATES[i]);
      expect(label).toMatch(/^[A-Z]/);
    }
    expect(new Set(labels).size).toBe(PERMIT_STATES.length);
  });

  it("list_shows_permits_as_rows_with_title_and_state", async () => {
    current = permitView({ state: "approved_blocked" });
    mockFetch(...siteRoutes());
    renderApp("/sites/s1/permits");
    const row = (await screen.findByRole("link", { name: "HOT-1" })).closest(
      "tr",
    );
    expect(row).not.toBeNull();
    const cells = within(row as HTMLElement);
    expect(
      await cells.findByText(/^Hot work in the level 2 plant room/i),
    ).toBeInTheDocument();
    expect(cells.getByText(stateName("approved_blocked"))).toBeInTheDocument();
    // An open permit is not listed under "Closed".
    await userEvent.setup().click(screen.getByRole("tab", { name: "Closed" }));
    expect(screen.queryByRole("link", { name: "HOT-1" })).toBeNull();
    expect(screen.getByText("No permits here.")).toBeInTheDocument();
  });

  it("permits_workspace_shows_queue_detail_and_context", async () => {
    current = permitView({ allowed_transitions: ["approve"] });
    verdictMapRows = [{ space: "L2-plant", decision: greenDecision }];
    mockFetch(...siteRoutes());
    await openDetail();
    // One page: "Permits" as the h1, the queue, the permit and its context.
    expect(
      screen.getByRole("heading", { level: 1, name: copy.permits.title }),
    ).toBeInTheDocument();
    const queue = screen.getByRole("table", { name: copy.permits.listLabel });
    expect(
      within(queue).getByRole("link", { name: "HOT-1" }),
    ).toBeInTheDocument();
    expect(screen.getByRole("list", { name: "Progress" })).toBeInTheDocument();
    expect(screen.getByRole("region", { name: "Details" })).toBeInTheDocument();
    expect(
      await screen.findByRole("region", { name: "History" }),
    ).toBeInTheDocument();
    const waiting = screen.getByRole("region", { name: "Waiting on" });
    expect(
      within(waiting).getByRole("button", { name: "Approve" }),
    ).toBeInTheDocument();
    expect(
      await screen.findByRole("region", { name: "Right now in this room" }),
    ).toBeInTheDocument();
    expect(screen.queryByText(copy.permits.pickPermit)).toBeNull();
    // Beside the queue, no back link; the breadcrumb names the permit.
    expect(screen.queryByRole("link", { name: copy.permits.back })).toBeNull();
    const crumbs = screen.getByRole("navigation", {
      name: copy.shell.breadcrumb,
    });
    expect(within(crumbs).getByText("HOT-1")).toHaveAttribute(
      "aria-current",
      "page",
    );
  });

  it("waiting_on_comes_before_details_in_the_dom", async () => {
    // Reading (and tab) order: what the permit waits on, with its actions,
    // comes before the details, also when the columns stack on a phone.
    current = permitView({ allowed_transitions: ["approve"] });
    mockFetch(...siteRoutes());
    await openDetail();
    const waiting = screen.getByRole("region", { name: "Waiting on" });
    const details = screen.getByRole("region", { name: "Details" });
    expect(
      waiting.compareDocumentPosition(details) &
        Node.DOCUMENT_POSITION_FOLLOWING,
    ).toBeTruthy();
  });

  it("pick_a_permit_when_none_selected", async () => {
    mockFetch(...siteRoutes());
    renderApp("/sites/s1/permits");
    expect(
      await screen.findByRole("heading", { name: copy.permits.pickPermit }),
    ).toBeInTheDocument();
    expect(
      await screen.findByRole("link", { name: "HOT-1" }),
    ).toBeInTheDocument();
    expect(screen.queryByRole("region", { name: "Waiting on" })).toBeNull();
    expect(screen.queryByRole("list", { name: "Progress" })).toBeNull();
  });

  it("selected_row_is_highlighted_and_current", async () => {
    const other = { ...permitView(), id: "HOT-2" };
    mockFetch(
      on("GET", "/api/sites/s1/permits", () => json(200, [current, other])),
      ...siteRoutes(),
    );
    const user = userEvent.setup();
    renderApp("/sites/s1/permits");
    const queue = await screen.findByRole("table", {
      name: copy.permits.listLabel,
    });
    const first = await within(queue).findByRole("link", { name: "HOT-1" });
    const second = within(queue).getByRole("link", { name: "HOT-2" });
    expect(first).not.toHaveAttribute("aria-current");
    expect(first.closest("tr")).not.toHaveAttribute("data-state");

    await user.click(first);
    await openDetailHeading();
    expect(first).toHaveAttribute("aria-current", "page");
    expect(first.closest("tr")).toHaveAttribute("data-state", "selected");
    // The id pill turns white on the selected row's blue tint (contrast).
    expect(first.closest("tr")?.className.split(/\s+/)).toContain("group");
    expect(first.className.split(/\s+/)).toContain(
      "group-data-[state=selected]:bg-card",
    );
    expect(second).not.toHaveAttribute("aria-current");
    expect(second.closest("tr")).not.toHaveAttribute("data-state");
  });

  it("phone_permit_opens_as_its_own_page", async () => {
    phone();
    mockFetch(...siteRoutes());
    const user = userEvent.setup();
    renderApp("/sites/s1/permits");
    // The list alone.
    const link = await screen.findByRole("link", { name: "HOT-1" });
    expect(
      screen.getByRole("heading", { level: 1, name: copy.permits.title }),
    ).toBeInTheDocument();
    expect(screen.queryByText(copy.permits.pickPermit)).toBeNull();

    // The permit as its own page: its title is the h1, no queue, a way back.
    await user.click(link);
    expect(
      await screen.findByRole("heading", {
        level: 1,
        name: "Hot work in the level 2 plant room",
      }),
    ).toBeInTheDocument();
    expect(
      screen.queryByRole("table", { name: copy.permits.listLabel }),
    ).toBeNull();
    expect(
      screen.queryByRole("heading", { level: 1, name: copy.permits.title }),
    ).toBeNull();
    expect(
      await screen.findByRole("region", { name: "Waiting on" }),
    ).toBeInTheDocument();
    const back = screen.getByRole("link", { name: copy.permits.back });
    expect(back).toHaveAttribute("href", "/sites/s1/permits");
    await user.click(back);
    expect(
      await screen.findByRole("table", { name: copy.permits.listLabel }),
    ).toBeInTheDocument();
  });

  it("actions_come_only_from_allowed_transitions", async () => {
    current = permitView({ allowed_transitions: ["approve", "reject"] });
    mockFetch(...siteRoutes());
    await openDetail();
    const actions = await screen.findByRole("region", { name: "Actions" });
    const buttons = within(actions)
      .getAllByRole("button")
      .map((b) => b.textContent);
    expect(buttons).toEqual(["Approve", "Reject"]);
  });

  it("a_step_refused_for_training_says_why_where_its_button_would_be", async () => {
    current = permitView({
      state: "approved",
      approved: true,
      blocked: [
        {
          transition: "issue",
          reason:
            "Your training for the Issuer role is not current: Permit issuer authorisation",
        },
      ],
    });
    mockFetch(...siteRoutes());
    await openDetail();
    const actions = await screen.findByRole("region", { name: "Actions" });
    // No step button: only the line's Why? link.
    expect(
      within(actions)
        .queryAllByRole("button")
        .filter((b) => b.textContent !== copy.help.why),
    ).toHaveLength(0);
    expect(
      within(actions).getByText(
        "Issue is refused: Your training for the Issuer role is not current: Permit issuer authorisation.",
      ),
    ).toHaveClass("permit__blocked");
  });

  it("blocked_step_why_opens_the_blocked_step_answer", async () => {
    const user = userEvent.setup();
    const line =
      "Issue is refused: Your training for the Issuer role is not current: Permit issuer authorisation.";
    current = permitView({
      state: "approved",
      approved: true,
      blocked: [
        {
          transition: "issue",
          reason: "Your training for the Issuer role is not current: Permit issuer authorisation",
        },
      ],
    });
    mockFetch(...siteRoutes());
    await openDetail();
    const actions = await screen.findByRole("region", { name: "Actions" });
    await user.click(within(actions).getByRole("button", { name: copy.help.why }));
    const sheet = await screen.findByRole("dialog");
    expect(within(sheet).getByText(line)).toBeInTheDocument();
    expect(
      within(sheet).getByRole("heading", { name: answerFor("blocked-step").title }),
    ).toBeInTheDocument();
  });

  it("override_blocked_why_opens_the_override_blocked_answer", async () => {
    const user = userEvent.setup();
    current = permitView({
      state: "active",
      approved: true,
      override_blocked: "No passing gas test covers Level 2 plant room",
    });
    mockFetch(...siteRoutes());
    await openDetail();
    const line = await screen.findByText(
      copy.permits.overrideBlocked("No passing gas test covers Level 2 plant room"),
    );
    const card = line.parentElement as HTMLElement;
    await user.click(within(card).getByRole("button", { name: copy.help.why }));
    const sheet = await screen.findByRole("dialog");
    expect(
      within(sheet).getByText(
        copy.permits.overrideBlocked("No passing gas test covers Level 2 plant room"),
      ),
    ).toBeInTheDocument();
    expect(
      within(sheet).getByRole("heading", { name: answerFor("override-blocked").title }),
    ).toBeInTheDocument();
  });

  it("phone_action_buttons_are_44px_tall", async () => {
    current = permitView({ allowed_transitions: ["approve", "reject"] });
    mockFetch(...siteRoutes());
    await openDetail();
    const actions = await screen.findByRole("region", { name: "Actions" });
    for (const b of within(actions).getAllByRole("button"))
      expect(b).toHaveClass("h-11");
  });

  it("no_actions_when_server_allows_none", async () => {
    mockFetch(...siteRoutes());
    await openDetail();
    const waiting = await screen.findByRole("region", { name: "Waiting on" });
    expect(within(waiting).queryAllByRole("button")).toHaveLength(0);
    expect(
      within(waiting).getByText("Nothing for you to do on this permit"),
    ).toBeInTheDocument();
  });

  it("requester_line_waits_for_members_and_never_shows_an_id", async () => {
    current = permitView({ state: "requested" });
    mockFetch(
      (req) =>
        req.url === "/api/sites/s1/members"
          ? new Promise<Response>(() => {})
          : undefined,
      ...siteRoutes(),
    );
    renderApp("/sites/s1/permits/HOT-1");
    await screen.findByRole("heading", {
      level: 2,
      name: "Hot work in the level 2 plant room",
    });
    expect(screen.queryByText(/Held by/)).toBeNull();
  });

  it("tag_header_and_step_bar", async () => {
    current = permitView({ state: "requested" });
    mockFetch(...siteRoutes());
    renderApp("/sites/s1/permits/HOT-1");
    expect(
      await screen.findByRole("heading", {
        level: 2,
        name: "Hot work in the level 2 plant room",
      }),
    ).toBeInTheDocument();
    // The permit's own tag (the breadcrumb and the queue name it too).
    const tag = screen
      .getByRole("heading", {
        level: 2,
        name: "Hot work in the level 2 plant room",
      })
      .closest("header");
    expect(within(tag as HTMLElement).getByText("HOT-1")).toBeInTheDocument();
    expect(await screen.findByText("Held by Alice")).toBeInTheDocument();
    const steps = within(
      screen.getByRole("list", { name: "Progress" }),
    ).getAllByRole("listitem");
    expect(steps.map((li) => li.getAttribute("data-step-state"))).toEqual([
      "current",
      "todo",
      "todo",
      "todo",
    ]);
    expect(steps[0]).toHaveAttribute("aria-current", "step");
    expect(steps[1]).not.toHaveAttribute("aria-current");
    expect(
      within(steps[0] as HTMLElement).getByText("Requested"),
    ).toBeInTheDocument();
  });

  it("step_bar_shows_the_side_mark_on_its_step", async () => {
    current = permitView({ state: "approved_blocked" });
    mockFetch(...siteRoutes());
    await openDetail();
    const steps = within(
      await screen.findByRole("list", { name: "Progress" }),
    ).getAllByRole("listitem");
    expect(
      within(steps[1] as HTMLElement).getByText("Approved: blocked"),
    ).toBeInTheDocument();
    expect(steps.map((li) => li.getAttribute("data-step-state"))).toEqual([
      "done",
      "current",
      "todo",
      "todo",
    ]);
  });

  it("holder_is_labelled_held_by_not_requested_by", async () => {
    current = permitView({ state: "active", approved: true, holder: "u-bob" });
    mockFetch(...siteRoutes());
    await openDetail();
    expect(await screen.findByText("Held by Bob")).toBeInTheDocument();
    expect(screen.queryByText(/Requested by/)).toBeNull();
  });

  it("override_from_requested_skips_the_approved_step", async () => {
    for (const state of [
      "active_overridden",
      "suspended",
      "suspended_system",
    ]) {
      current = permitView({ state, approved: false });
      mockFetch(...siteRoutes());
      const { unmount } = renderApp("/sites/s1/permits/HOT-1");
      const steps = within(
        await screen.findByRole("list", { name: "Progress" }),
      ).getAllByRole("listitem");
      expect(
        steps.map((li) => li.getAttribute("data-step-state")),
        state,
      ).toEqual(["done", "skipped", "current", "todo"]);
      expect(
        within(steps[1] as HTMLElement).getByText(
          "Approved: skipped (override)",
        ),
      ).toBeInTheDocument();
      const facts = screen.getByRole("region", { name: "Details" });
      expect(within(facts).getByText("Approved")).toBeInTheDocument();
      expect(within(facts).getByText("No")).toBeInTheDocument();
      unmount();
    }
  });

  it("closed_unapproved_shows_not_approved_step", async () => {
    current = permitView({ state: "closed", approved: false });
    mockFetch(...siteRoutes());
    await openDetail();
    const steps = within(
      await screen.findByRole("list", { name: "Progress" }),
    ).getAllByRole("listitem");
    expect(steps[1]).not.toHaveTextContent("(done)");
    expect(
      within(steps[1] as HTMLElement).getByText("Approved: skipped (override)"),
    ).toBeInTheDocument();
  });

  it("expired_from_approved_shows_active_by_history", async () => {
    // The clock expired an approved permit that was never issued: Active is not done.
    current = permitView({ state: "expired", approved: true });
    mockFetch(...siteRoutes());
    const { unmount } = renderApp("/sites/s1/permits/HOT-1");
    const history = await screen.findByRole("region", { name: "History" });
    // The history has loaded (and records no run).
    await within(history).findByText("No events yet.");
    const steps = within(
      await screen.findByRole("list", { name: "Progress" }),
    ).getAllByRole("listitem");
    expect(steps.map((li) => li.getAttribute("data-step-state"))).toEqual([
      "done",
      "done",
      "todo",
      "current",
    ]);
    unmount();

    // Its history records an issue that left it active: Active is done.
    const log = [
      {
        seq: 2,
        kind: "permit_transitioned",
        recorded_at: "2026-11-23T09:02:00Z",
        hash: "h",
        event: {
          kind: "permit_transitioned",
          now: "2026-11-23T09:02:00Z",
          by: "u-bob",
          permit: "HOT-1",
          transition: { name: "issue" },
          outcome: { result: "state", state: "active" },
          decision: null,
          rechecks: [],
          signature: null,
        },
      },
    ];
    mockFetch(
      (req) =>
        req.url.startsWith("/api/sites/s1/events?")
          ? json(200, log)
          : undefined,
      ...siteRoutes(),
    );
    renderApp("/sites/s1/permits/HOT-1");
    await waitFor(() => {
      const items = within(
        screen.getByRole("list", { name: "Progress" }),
      ).getAllByRole("listitem");
      expect(items.map((li) => li.getAttribute("data-step-state"))).toEqual([
        "done",
        "done",
        "done",
        "current",
      ]);
    });
  });

  it("waiting_line_counts_a_control_to_confirm", async () => {
    current = permitView({
      state: "approved",
      approved: true,
      can_confirm: ["fire-watch"],
    });
    mockFetch(...siteRoutes());
    await openDetail();
    const waiting = await screen.findByRole("region", { name: "Waiting on" });
    expect(
      await within(waiting).findByText("You, as requester"),
    ).toBeInTheDocument();
    expect(
      within(waiting).queryByText("Nothing for you to do on this permit"),
    ).toBeNull();
  });

  it("rejected_unapproved_says_not_approved", async () => {
    current = permitView({ state: "rejected", approved: false });
    mockFetch(...siteRoutes());
    await openDetail();
    const steps = within(
      await screen.findByRole("list", { name: "Progress" }),
    ).getAllByRole("listitem");
    expect(
      within(steps[1] as HTMLElement).getByText("Approved: not approved"),
    ).toBeInTheDocument();
    expect(steps[2]).toHaveTextContent("(not yet)");
  });

  it("approved_permit_overridden_keeps_approved_done", async () => {
    current = permitView({ state: "active_overridden", approved: true });
    mockFetch(...siteRoutes());
    await openDetail();
    const steps = within(
      await screen.findByRole("list", { name: "Progress" }),
    ).getAllByRole("listitem");
    expect(steps.map((li) => li.getAttribute("data-step-state"))).toEqual([
      "done",
      "done",
      "current",
      "todo",
    ]);
    const facts = screen.getByRole("region", { name: "Details" });
    expect(within(facts).queryByText("No")).toBeNull();
  });

  it("waiting_line_does_not_promise_buttons_on_old_data", async () => {
    current = permitView({ allowed_transitions: ["approve"] });
    const stream = pushableStream();
    let failing = false;
    mockFetch(
      stream.route,
      (req) =>
        failing && req.url === "/api/sites/s1/permits/HOT-1"
          ? json(500, { error: "internal", message: "boom" })
          : undefined,
      ...siteRoutes(),
    );
    await openDetail();
    const waiting = await screen.findByRole("region", { name: "Waiting on" });
    expect(
      await within(waiting).findByText("You, as requester"),
    ).toBeInTheDocument();
    failing = true;
    stream.push(frame(41, "permit_transitioned"));
    expect(
      await within(waiting).findByText(copy.permits.actionsOff),
    ).toBeInTheDocument();
    expect(within(waiting).queryByText(/^You, as/)).toBeNull();
    expect(within(waiting).getAllByText(copy.permits.actionsOff)).toHaveLength(
      1,
    );
    expect(
      within(waiting).getByRole("button", { name: "Approve" }),
    ).toBeDisabled();
  });

  it("times_on_the_detail_are_short_local_times", async () => {
    current = permitView({
      state: "active_overridden",
      approved: true,
      override: {
        by: "u-bob",
        category: "fire",
        reason: "x",
        expires_at: "2020-03-04T09:05:00",
        from: "approved",
      },
      last_decision: { ...greenDecision, evaluated_at: "2020-03-04T09:06:00" },
    });
    mockFetch(...siteRoutes());
    await openDetail();
    expect(await screen.findByText("4 Mar 2020 09:05")).toBeInTheDocument();
    expect(
      screen.getByText(/Decided by the server at 4 Mar 2020 09:06/),
    ).toBeInTheDocument();
  });

  it("where_overlaps_and_exact_volume", async () => {
    current = permitView({ volume: box(1, 2, 4, 5, 6, 6) });
    mockFetch(...siteRoutes());
    await openDetail();
    expect(
      await screen.findByText(/Overlaps Level 2 plant room/),
    ).toBeInTheDocument();
    const exact = screen.getByText("Exact volume").closest("details");
    expect(exact).not.toBeNull();
    expect(exact).not.toHaveAttribute("open");
    expect(
      within(exact as HTMLElement).getByText(/\(1, 2, 4\).*\(5, 6, 6\)/),
    ).toBeInTheDocument();
  });

  it("where_outside_any_mapped_room", async () => {
    current = permitView({ volume: box(500, 500, 0, 510, 510, 2) });
    mockFetch(...siteRoutes());
    await openDetail();
    expect(
      await screen.findByText("Outside any mapped room"),
    ).toBeInTheDocument();
    expect(
      screen.getByRole("heading", { level: 2, name: "Hot work, permit HOT-1" }),
    ).toBeInTheDocument();
    expect(
      screen.queryByRole("region", { name: "Right now in this room" }),
    ).toBeNull();
  });

  it("waiting_on_shows_actions_only_for_you", async () => {
    current = permitView({ allowed_transitions: ["approve", "reject"] });
    mockFetch(...siteRoutes());
    await openDetail();
    const waiting = await screen.findByRole("region", { name: "Waiting on" });
    expect(
      await within(waiting).findByText("You, as requester"),
    ).toBeInTheDocument();
    const buttons = within(waiting).getAllByRole("button");
    expect(buttons.map((b) => b.textContent)).toEqual(["Approve", "Reject"]);
    // The primary action first, the others outlined.
    expect(buttons[0]).toHaveAttribute("data-variant", "default");
    expect(buttons[1]).not.toHaveAttribute("data-variant", "default");
  });

  it("waiting_on_nothing_has_no_buttons", async () => {
    mockFetch(...siteRoutes());
    await openDetail();
    const waiting = await screen.findByRole("region", { name: "Waiting on" });
    expect(
      within(waiting).getByText("Nothing for you to do on this permit"),
    ).toBeInTheDocument();
    expect(within(waiting).queryAllByRole("button")).toHaveLength(0);
  });

  it("unknown_state_shows_raw_name", async () => {
    current = permitView({ state: "future_state" });
    mockFetch(...siteRoutes());
    await openDetail();
    const steps = within(
      await screen.findByRole("list", { name: "Progress" }),
    ).getAllByRole("listitem");
    expect(steps.map((li) => li.getAttribute("data-step-state"))).toEqual([
      "todo",
      "todo",
      "todo",
      "todo",
    ]);
    expect(screen.getByText("future_state")).toBeInTheDocument();
    const waiting = screen.getByRole("region", { name: "Waiting on" });
    expect(
      within(waiting).getByText("Nothing for you to do on this permit"),
    ).toBeInTheDocument();
  });

  it("room_answer_follows_the_verdict_map", async () => {
    verdictMapRows = [
      { space: "L2-plant", decision: { ...greenDecision, verdict: "red" } },
    ];
    mockFetch(...siteRoutes());
    await openDetail();
    const box_ = await screen.findByRole("region", {
      name: "Right now in this room",
    });
    expect(within(box_).getByText("Level 2 plant room")).toBeInTheDocument();
    expect(
      await within(box_).findByText("No, not right now"),
    ).toBeInTheDocument();
  });

  it("room_answer_grey_when_not_current", async () => {
    // No decision for the room (a partial map): grey, never blank or green.
    verdictMapRows = [];
    mockFetch(...siteRoutes());
    await openDetail();
    const box_ = await screen.findByRole("region", {
      name: "Right now in this room",
    });
    expect(within(box_).getByText("Not current")).toBeInTheDocument();
    expect(within(box_).queryByText("Yes")).toBeNull();
  });

  it("room_answer_grey_when_the_map_fails", async () => {
    verdictMapRows = [{ space: "L2-plant", decision: greenDecision }];
    mockFetch(
      (req) =>
        req.url.startsWith("/api/sites/s1/verdict-map?")
          ? json(503, { error: "busy", message: "busy" })
          : undefined,
      ...siteRoutes(),
    );
    await openDetail();
    const box_ = await screen.findByRole("region", {
      name: "Right now in this room",
    });
    expect(within(box_).getByText("Not current")).toBeInTheDocument();
    expect(within(box_).queryByText("Yes")).toBeNull();
  });

  it("suspend_requires_reason", async () => {
    current = permitView({ state: "active", allowed_transitions: ["suspend"] });
    const { seen } = mockFetch(
      on("POST", "/api/sites/s1/permits/HOT-1/transitions", (req) =>
        json(
          201,
          transitioned(
            req.body && (req.body as { transition: unknown }).transition,
            { result: "state", state: "suspended" },
          ),
        ),
      ),
      ...siteRoutes(),
    );
    const user = userEvent.setup();
    await openDetail();
    await user.click(await screen.findByRole("button", { name: "Suspend" }));
    const reason = screen.getByLabelText("Reason for suspending");
    await user.click(screen.getByRole("button", { name: "Continue to sign" }));
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(screen.getByText("Give a reason.")).toBeInTheDocument();

    await user.type(reason, "Gas alarm in the plant room");
    await user.click(screen.getByRole("button", { name: "Continue to sign" }));
    const dialog = await signDialog(user);
    expect(dialog).toHaveAccessibleName("Sign: suspend permit");
    await within(dialog).findByText(/The permit is now suspended/);
    const sent = posts(seen, "/api/sites/s1/permits/HOT-1/transitions");
    expect(sent).toHaveLength(1);
    expect(sent[0]?.body).toEqual({
      transition: { name: "suspend", reason: "Gas alarm in the plant room" },
      signing_ticket: TICKET,
      statement_hash: HASH.suspend,
    });
  });

  it("handover_lists_members_except_holder", async () => {
    current = permitView({
      state: "active",
      allowed_transitions: ["handover"],
    });
    const { seen } = mockFetch(
      on("POST", "/api/sites/s1/permits/HOT-1/transitions", () =>
        json(
          201,
          transitioned({ name: "handover", to: "u-bob" }, { result: "ok" }),
        ),
      ),
      ...siteRoutes(),
    );
    const user = userEvent.setup();
    await openDetail();
    await user.click(await screen.findByRole("button", { name: "Hand over" }));
    const select = await screen.findByLabelText("Hand over to");
    await waitFor(() =>
      expect(within(select).getAllByRole("option").length).toBeGreaterThan(1),
    );
    const options = within(select)
      .getAllByRole("option")
      .map((o) => o.textContent);
    // The holder (Alice) is not offered; a member without a name shows "Someone".
    expect(options).toEqual(["Choose a member", "Bob", "Someone"]);

    await user.selectOptions(select, "u-bob");
    await user.click(screen.getByRole("button", { name: "Continue to sign" }));
    const dialog = await signDialog(user);
    expect(dialog).toHaveAccessibleName("Sign: hand over permit");
    await within(dialog).findByRole("heading", { name: "Done" });
    expect(
      posts(seen, "/api/sites/s1/permits/HOT-1/transitions")[0]?.body,
    ).toEqual({
      transition: { name: "handover", to: "u-bob" },
      signing_ticket: TICKET,
      statement_hash: HASH.handover,
    });
  });

  it("confirm_control_uses_confirm_control_statement", async () => {
    current = permitView({
      state: "approved",
      approved: true,
      can_confirm: ["fire-watch"],
    });
    const { seen } = mockFetch(
      on("POST", "/api/sites/s1/permits/HOT-1/controls", () =>
        json(
          201,
          recorded({
            kind: "control_confirmed",
            permit: "HOT-1",
            control: "fire-watch",
            outcome: { result: "ok" },
            signature: null,
          }),
        ),
      ),
      ...siteRoutes(),
    );
    const user = userEvent.setup();
    await openDetail();
    await user.click(
      await screen.findByRole("button", { name: "Confirm fire-watch" }),
    );
    const dialog = await screen.findByRole("dialog");
    expect(dialog).toHaveAccessibleName("Sign: confirm control");
    expect(
      await within(dialog).findByText("Statement text for confirm_control."),
    ).toBeInTheDocument();
    await signDialog(user);
    await within(dialog).findByRole("heading", { name: "Done" });
    const sent = posts(seen, "/api/sites/s1/permits/HOT-1/controls");
    expect(sent).toHaveLength(1);
    expect(sent[0]?.body).toEqual({
      control: "fire-watch",
      signing_ticket: TICKET,
      statement_hash: HASH.confirm_control,
    });
    expect(posts(seen, "/api/sites/s1/permits/HOT-1/transitions")).toHaveLength(
      0,
    );
  });

  it("concurrent_transition_shows_refusal_and_refreshes", async () => {
    current = permitView({ allowed_transitions: ["approve"] });
    const { seen } = mockFetch(
      on("POST", "/api/sites/s1/permits/HOT-1/transitions", () => {
        // Someone else rejected it first.
        current = permitView({ state: "rejected", allowed_transitions: [] });
        return json(
          201,
          transitioned(
            { name: "approve" },
            { result: "error", error: "InvalidTransition" },
          ),
        );
      }),
      ...siteRoutes(),
    );
    const user = userEvent.setup();
    await openDetail();
    await user.click(await screen.findByRole("button", { name: "Approve" }));
    const before = permitGets(seen).length;
    const dialog = await signDialog(user);
    expect(
      await within(dialog).findByText(
        "This step is not allowed in the permit's current state.",
      ),
    ).toBeInTheDocument();
    expect(
      within(dialog).getByText("When you signed, the permit was requested."),
    ).toBeInTheDocument();
    await user.click(within(dialog).getByRole("button", { name: "Close" }));

    await waitFor(() =>
      expect(permitGets(seen).length).toBeGreaterThan(before),
    );
    expect(await screen.findByText("Closed: rejected")).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Approve" })).toBeNull();
  });

  it("forbidden_refusal_names_roles_from_catalog", async () => {
    current = permitView({ allowed_transitions: ["approve"] });
    mockFetch(
      on("POST", "/api/sites/s1/permits/HOT-1/transitions", () =>
        json(
          201,
          transitioned(
            { name: "approve" },
            { result: "error", error: "Forbidden" },
          ),
        ),
      ),
      ...siteRoutes(),
    );
    const user = userEvent.setup();
    await openDetail();
    await user.click(await screen.findByRole("button", { name: "Approve" }));
    const dialog = await signDialog(user);
    expect(
      await within(dialog).findByText("Needed role: area authority."),
    ).toBeInTheDocument();
  });

  it("create_permit_window_limited_by_permit_type", async () => {
    const { seen } = mockFetch(
      on("POST", "/api/sites/s1/permits", () =>
        json(
          201,
          recorded({
            kind: "permit_created",
            permit: "HOT-2",
            permit_type: "core/hot-work",
            holder: "u-alice",
            volume: PLANT_SHAPE,
            window: { start: "", end: null },
            outcome: { result: "ok" },
          }),
        ),
      ),
      ...siteRoutes(),
    );
    const user = userEvent.setup();
    renderApp("/sites/s1/permits");
    await user.click(await screen.findByRole("button", { name: "New permit" }));
    const form = await screen.findByRole("form", { name: "New permit" });
    await user.selectOptions(
      await within(form).findByLabelText("Space"),
      "L2-plant",
    );

    const start = within(form).getByLabelText("Start");
    const end = within(form).getByLabelText("End");
    fireEvent.change(start, { target: { value: "2026-11-24T08:00" } });
    expect(end).toHaveAttribute("max", "2026-11-24T16:00");
    fireEvent.change(end, { target: { value: "2026-11-24T17:00" } });
    await user.click(
      within(form).getByRole("button", { name: "Create permit" }),
    );
    expect(
      await within(form).findByText(/at most 8 hours/),
    ).toBeInTheDocument();
    expect(posts(seen, "/api/sites/s1/permits")).toHaveLength(0);

    fireEvent.change(end, { target: { value: "2026-11-24T16:00" } });
    await user.click(
      within(form).getByRole("button", { name: "Create permit" }),
    );
    await waitFor(() =>
      expect(posts(seen, "/api/sites/s1/permits")).toHaveLength(1),
    );
    const body = posts(seen, "/api/sites/s1/permits")[0]?.body as {
      window: { start: string; end: string };
    };
    expect(Date.parse(body.window.end) - Date.parse(body.window.start)).toBe(
      8 * 3600_000,
    );
    expect(body.window.start).toBe(
      new Date(2026, 10, 24, 8, 0).toISOString().replace(/\.\d{3}Z$/, "Z"),
    );
  });

  it("create_permit_from_space_sends_space_shape", async () => {
    const { seen } = mockFetch(
      on("POST", "/api/sites/s1/permits", () =>
        json(
          201,
          recorded({
            kind: "permit_created",
            permit: "HOT-2",
            permit_type: "core/hot-work",
            holder: "u-alice",
            volume: PLANT_SHAPE,
            window: { start: "", end: null },
            outcome: { result: "ok" },
          }),
        ),
      ),
      ...siteRoutes(),
    );
    const user = userEvent.setup();
    renderApp("/sites/s1/permits");
    await user.click(await screen.findByRole("button", { name: "New permit" }));
    const form = await screen.findByRole("form", { name: "New permit" });
    // Suggested from the type and the permits already there; holder defaults to self.
    await waitFor(() =>
      expect(within(form).getByLabelText("Permit id")).toHaveValue("HOT-2"),
    );
    await waitFor(() =>
      expect(within(form).getByLabelText("Holder")).toHaveValue("u-alice"),
    );
    await user.selectOptions(within(form).getByLabelText("Space"), "L2-plant");
    await user.click(
      within(form).getByRole("button", { name: "Create permit" }),
    );

    await waitFor(() =>
      expect(posts(seen, "/api/sites/s1/permits")).toHaveLength(1),
    );
    const body = posts(seen, "/api/sites/s1/permits")[0]?.body as Record<
      string,
      unknown
    >;
    expect(body.permit).toBe("HOT-2");
    expect(body.permit_type).toBe("core/hot-work");
    expect(body.holder).toBe("u-alice");
    expect(body.volume).toEqual(PLANT_SHAPE);
    expect(
      await screen.findByRole("heading", { name: "Done" }),
    ).toBeInTheDocument();
    expect(screen.getByRole("link", { name: "Open HOT-2" })).toHaveAttribute(
      "href",
      "/sites/s1/permits/HOT-2",
    );
  });

  it("create_permit_numeric_box", async () => {
    const { seen } = mockFetch(
      on("POST", "/api/sites/s1/permits", () =>
        json(
          201,
          recorded({
            kind: "permit_created",
            permit: "HOT-2",
            permit_type: "core/hot-work",
            holder: "u-alice",
            volume: PLANT_SHAPE,
            window: { start: "", end: null },
            outcome: { result: "error", error: "Geometry" },
          }),
        ),
      ),
      ...siteRoutes(),
    );
    const user = userEvent.setup();
    renderApp("/sites/s1/permits");
    await user.click(await screen.findByRole("button", { name: "New permit" }));
    const form = await screen.findByRole("form", { name: "New permit" });
    await user.click(within(form).getByRole("radio", { name: "Numeric box" }));
    const values: Record<string, string> = {
      "Min x": "1",
      "Min y": "2",
      "Min z": "0",
      "Max x": "3",
      "Max y": "4",
      "Max z": "2.5",
    };
    for (const [label, v] of Object.entries(values)) {
      await user.type(within(form).getByLabelText(label), v);
    }
    await user.click(
      within(form).getByRole("button", { name: "Create permit" }),
    );
    await waitFor(() =>
      expect(posts(seen, "/api/sites/s1/permits")).toHaveLength(1),
    );
    expect(
      (posts(seen, "/api/sites/s1/permits")[0]?.body as { volume: unknown })
        .volume,
    ).toEqual(box(1, 2, 0, 3, 4, 2.5));
    // A recorded refusal is shown in plain words.
    expect(
      await screen.findByText("The volume is not valid."),
    ).toBeInTheDocument();
  });

  it("detail_shows_handover_override_and_controls", async () => {
    current = permitView({
      state: "active_overridden",
      approved: true,
      controls: [
        {
          kind: "fire-watch",
          confirmed_by: "u-bob",
          valid_until: "2026-11-23T11:00:00Z",
        },
        { kind: "gas-test", confirmed_by: null, valid_until: null },
      ],
      override: {
        by: "u-bob",
        reason: "Leak repair",
        category: "emergency-repair",
        signed_at: "2026-11-23T09:00:00Z",
        expires_at: "2026-11-23T09:30:00Z",
        from: "approved",
      },
      pending_handover: {
        to: "u-bob",
        offered_by: "u-alice",
        offered_at: "2026-11-23T09:10:00Z",
      },
      last_decision: {
        verdict: "red",
        controls: [],
        reasons: [
          {
            code: "conflict",
            source: "core/gas-line",
            message: "Gas-line work is active.",
            related: [],
          },
        ],
        evaluated_at: "2026-11-23T09:00:00Z",
        packs: [],
      },
    });
    mockFetch(...siteRoutes());
    await openDetail();
    const overrideBox = await screen.findByRole("region", {
      name: "Emergency override",
    });
    expect(within(overrideBox).getByText("Leak repair")).toBeInTheDocument();
    const handover = screen.getByRole("region", { name: "Pending handover" });
    expect(await within(handover).findByText("Bob")).toBeInTheDocument();
    const controls = screen.getByRole("region", { name: "Controls" });
    expect(within(controls).getByText("gas-test")).toBeInTheDocument();
    expect(within(controls).getByText("Not confirmed")).toBeInTheDocument();
    const decision = screen.getByRole("region", { name: "Last decision" });
    expect(
      within(decision).getByText("Gas-line work is active."),
    ).toBeInTheDocument();
  });

  it("history_lists_this_permits_events_from_the_log", async () => {
    const row = (seq: number, event: Record<string, unknown>) => ({
      seq,
      kind: event.kind,
      recorded_at: `2026-11-23T09:0${seq}:00Z`,
      hash: "h",
      event: { now: "2026-11-23T09:00:00Z", ...event },
    });
    const log = [
      row(1, {
        kind: "permit_created",
        by: "u-alice",
        permit: "HOT-1",
        permit_type: "core/hot-work",
        holder: "u-alice",
        volume: PLANT_SHAPE,
        window: { start: "", end: null },
        outcome: { result: "ok" },
      }),
      row(2, {
        kind: "permit_created",
        by: "u-bob",
        permit: "GAS-1",
        permit_type: "core/gas-line",
        holder: "u-bob",
        volume: PLANT_SHAPE,
        window: { start: "", end: null },
        outcome: { result: "ok" },
      }),
      row(3, {
        kind: "permit_transitioned",
        by: "u-bob",
        permit: "HOT-1",
        transition: { name: "approve" },
        outcome: { result: "error", error: "Forbidden" },
        decision: null,
        rechecks: [],
        signature: null,
      }),
      row(4, {
        kind: "area_closed",
        by: "u-bob",
        area: "EVAC-1",
        label: "Evacuation",
        volume: PLANT_SHAPE,
        window: { start: "", end: null },
        outcome: { result: "ok" },
        rechecks: [
          {
            activity: "HOT-1",
            decision: {
              verdict: "red",
              controls: [],
              reasons: [],
              evaluated_at: "",
              packs: [],
            },
          },
        ],
      }),
    ];
    const { seen } = mockFetch(
      (req) =>
        req.url.startsWith("/api/sites/s1/events?")
          ? json(200, log)
          : undefined,
      ...siteRoutes(),
    );
    await openDetail();
    const history = await screen.findByRole("region", { name: "History" });
    const items = await within(history).findAllByRole("listitem");
    // Newest first; GAS-1's event is not this permit's.
    expect(
      items.map((i) => i.querySelector(".history__what")?.textContent),
    ).toEqual([
      "Re-checked by the safety engine after: area closed",
      "Approve permit",
      "Created",
    ]);
    expect(
      within(items[1] as HTMLElement).getByText(/Your roles do not allow this/),
    ).toBeInTheDocument();
    expect(
      await within(items[2] as HTMLElement).findByText("Alice"),
    ).toBeInTheDocument();
    const reads = seen.filter((r) => r.url.startsWith("/api/sites/s1/events?"));
    expect(reads[0]?.url).toBe("/api/sites/s1/events?from=0&limit=500");
  });

  it("cancelled_result_still_refetches", async () => {
    current = permitView({ allowed_transitions: ["approve"] });
    const { seen } = mockFetch(...siteRoutes());
    const user = userEvent.setup();
    await openDetail();
    await user.click(await screen.findByRole("button", { name: "Approve" }));
    const dialog = await screen.findByRole("dialog");
    await within(dialog).findByText("Statement text for approve.");
    const before = permitGets(seen).length;
    await user.click(within(dialog).getByRole("button", { name: "Cancel" }));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    await waitFor(() =>
      expect(permitGets(seen).length).toBeGreaterThan(before),
    );
  });

  it("ask_form_closes_when_transition_no_longer_allowed", async () => {
    current = permitView({ state: "active", allowed_transitions: ["suspend"] });
    const stream = pushableStream();
    mockFetch(stream.route, ...siteRoutes());
    const user = userEvent.setup();
    await openDetail();
    await user.click(await screen.findByRole("button", { name: "Suspend" }));
    expect(screen.getByLabelText("Reason for suspending")).toBeInTheDocument();
    current = permitView({
      state: "suspended",
      allowed_transitions: ["resume"],
    });
    stream.push(frame(41, "permit_transitioned"));
    expect(
      await screen.findByRole("button", { name: "Resume" }),
    ).toBeInTheDocument();
    expect(screen.queryByLabelText("Reason for suspending")).toBeNull();
  });

  it("failed_refetch_turns_actions_off", async () => {
    current = permitView({ allowed_transitions: ["approve"] });
    const stream = pushableStream();
    let failing = false;
    mockFetch(
      stream.route,
      (req) =>
        failing && req.url === "/api/sites/s1/permits/HOT-1"
          ? json(500, { error: "internal", message: "boom" })
          : undefined,
      ...siteRoutes(),
    );
    await openDetail();
    expect(
      await screen.findByRole("button", { name: "Approve" }),
    ).toBeEnabled();
    failing = true;
    stream.push(frame(41, "permit_transitioned"));
    expect(
      await screen.findByText(/This permit may be out of date/),
    ).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Approve" })).toBeDisabled();
  });

  it("retrying_refetch_greys_permit_decision", async () => {
    current = permitView({
      state: "active",
      approved: true,
      last_decision: greenDecision,
    });
    const stream = pushableStream();
    let failing = false;
    mockFetch(
      stream.route,
      (req) =>
        failing && req.url === "/api/sites/s1/permits/HOT-1"
          ? json(503, { error: "busy", message: "busy" })
          : undefined,
      ...siteRoutes(),
    );
    // The app's own retry policy: 5xx is retried twice, with a backoff.
    renderApp("/sites/s1/permits/HOT-1", { retries: true });
    const decision = await screen.findByRole("region", {
      name: copy.permits.lastDecision,
    });
    await waitFor(() =>
      expect(
        within(decision).getByText(copy.verdict.green),
      ).toBeInTheDocument(),
    );

    failing = true;
    stream.push(frame(41, "permit_transitioned"));
    // Retrying (no error yet): the last decision is out of date.
    await waitFor(() =>
      expect(
        within(decision).getByText(copy.verdict.unknown),
      ).toBeInTheDocument(),
    );
    expect(within(decision).queryByText(copy.verdict.green)).toBeNull();
    expect(screen.queryByText(/This permit may be out of date/)).toBeNull();

    failing = false;
    await waitFor(
      () =>
        expect(
          within(decision).getByText(copy.verdict.green),
        ).toBeInTheDocument(),
      {
        timeout: 5_000,
      },
    );
  });

  it("permit_reshown_after_invalidation_greys_until_fresh", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    current = permitView({
      state: "active",
      approved: true,
      last_decision: greenDecision,
    });
    const stream = pushableStream();
    let release: (() => void) | null = null;
    let hold = false;
    mockFetch(
      stream.route,
      (req) => {
        if (!hold || req.url !== "/api/sites/s1/permits/HOT-1")
          return undefined;
        return new Promise<Response>((resolve) => {
          release = () => resolve(json(200, current));
        });
      },
      ...siteRoutes(),
    );
    await openDetail();
    const first = await screen.findByRole("region", {
      name: copy.permits.lastDecision,
    });
    await waitFor(() =>
      expect(within(first).getByText(copy.verdict.green)).toBeInTheDocument(),
    );

    // To the list: the permit stays cached, unobserved, and an event
    // invalidates it there.
    // (Beside the queue there is no back link: the breadcrumb leads to the list.)
    const crumbs = screen.getByRole("navigation", {
      name: copy.shell.breadcrumb,
    });
    fireEvent.click(
      within(crumbs).getByRole("link", { name: copy.permits.title }),
    );
    const link = await screen.findByRole("link", { name: "HOT-1" });
    stream.push(frame(42, "permit_transitioned"));
    await act(() => vi.advanceTimersByTimeAsync(2_000));

    // Back to the permit: the cached decision is known to be out of date.
    hold = true;
    fireEvent.click(link);
    const decision = await screen.findByRole("region", {
      name: copy.permits.lastDecision,
    });
    expect(
      within(decision).getByText(copy.verdict.unknown),
    ).toBeInTheDocument();
    expect(within(decision).queryByText(copy.verdict.green)).toBeNull();
    await waitFor(() => expect(release).not.toBeNull());

    act(() => (release as (() => void) | null)?.());
    await waitFor(() =>
      expect(
        within(decision).getByText(copy.verdict.green),
      ).toBeInTheDocument(),
    );
  });

  it("site_refetch_failure_keeps_open_dialog", async () => {
    current = permitView({ allowed_transitions: ["approve"] });
    const stream = pushableStream();
    let siteFails = false;
    mockFetch(
      stream.route,
      (req) =>
        siteFails && req.method === "GET" && req.url === "/api/sites/s1"
          ? json(500, { error: "internal", message: "boom" })
          : undefined,
      ...siteRoutes(),
    );
    const user = userEvent.setup();
    await openDetail();
    await user.click(await screen.findByRole("button", { name: "Approve" }));
    const dialog = await screen.findByRole("dialog");
    await within(dialog).findByText("Statement text for approve.");
    await user.click(
      within(dialog).getByRole("checkbox", {
        name: "I have read this statement",
      }),
    );

    // A role change refetches everything of the site; the site read fails.
    siteFails = true;
    stream.push(frame(43, "role_granted"));
    expect(
      await screen.findByText(copy.shell.siteRefreshFailed(copy.errors.server)),
    ).toBeInTheDocument();
    // The dialog (and what was ticked in it) is still there.
    expect(screen.getByRole("dialog")).toBe(dialog);
    expect(
      within(dialog).getByRole("checkbox", {
        name: "I have read this statement",
      }),
    ).toBeChecked();
    // The screen behind the modal dialog is still mounted.
    expect(
      screen.getByRole("heading", {
        level: 2,
        name: /hot work/i,
        hidden: true,
      }),
    ).toBeInTheDocument();

    // Retry from the banner (behind the modal, so after closing it): the
    // banner goes once the site loads.
    await user.click(within(dialog).getByRole("button", { name: "Cancel" }));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    siteFails = false;
    const banner = screen
      .getByText(copy.shell.siteRefreshFailed(copy.errors.server))
      .closest('[role="alert"]');
    await user.click(
      within(banner as HTMLElement).getByRole("button", {
        name: copy.errors.retry,
      }),
    );
    await waitFor(() =>
      expect(
        screen.queryByText(copy.shell.siteRefreshFailed(copy.errors.server)),
      ).toBeNull(),
    );
  });

  it("history_starts_from_recent_window", async () => {
    siteSeq = 5000;
    const { seen } = mockFetch(...siteRoutes());
    await openDetail();
    const history = await screen.findByRole("region", { name: "History" });
    await within(history).findByText(
      "No events for this permit in the recent part of the site log.",
    );
    expect(eventReads(seen)).toEqual([
      "/api/sites/s1/events?from=3000&limit=500",
    ]);
    expect(
      within(history).getByRole("button", { name: "Show older events" }),
    ).toBeInTheDocument();
  });

  it("history_show_older_pages_backwards", async () => {
    siteSeq = 5000;
    const created = logRow(1500, {
      kind: "permit_created",
      by: "u-alice",
      permit: "HOT-1",
      permit_type: "core/hot-work",
      holder: "u-alice",
      volume: PLANT_SHAPE,
      window: { start: "", end: null },
      outcome: { result: "ok" },
    });
    const fillers = (from: number, n: number) =>
      Array.from({ length: n }, (_, i) =>
        logRow(from + i, {
          kind: "ticked",
          changed: [],
          outcome: { result: "ok" },
          rechecks: [],
        }),
      );
    const { seen } = mockFetch(
      (req) => {
        if (!req.url.startsWith("/api/sites/s1/events?")) return undefined;
        const q = new URL(req.url, "http://x").searchParams;
        const from = Number(q.get("from"));
        const limit = Number(q.get("limit"));
        if (from >= 3000) return json(200, []);
        // The log before 3000: one event of HOT-1 at 1500, ticks elsewhere.
        const rows = fillers(from, Math.min(limit, 3000 - from)).map((r) =>
          r.seq === 1500 ? created : r,
        );
        return json(200, rows);
      },
      ...siteRoutes(),
    );
    const user = userEvent.setup();
    await openDetail();
    const history = await screen.findByRole("region", { name: "History" });
    await user.click(
      await within(history).findByRole("button", { name: "Show older events" }),
    );
    expect(await within(history).findByText("Created")).toBeInTheDocument();
    expect(eventReads(seen)).toEqual([
      "/api/sites/s1/events?from=3000&limit=500",
      "/api/sites/s1/events?from=1000&limit=500",
      "/api/sites/s1/events?from=1500&limit=500",
      "/api/sites/s1/events?from=2000&limit=500",
      "/api/sites/s1/events?from=2500&limit=500",
    ]);
    // Older again: the window before 1000, then nothing older is left.
    await user.click(
      within(history).getByRole("button", { name: "Show older events" }),
    );
    await waitFor(() =>
      expect(
        within(history).queryByRole("button", { name: /older events/ }),
      ).toBeNull(),
    );
    expect(eventReads(seen).slice(5)).toEqual([
      "/api/sites/s1/events?from=0&limit=500",
      "/api/sites/s1/events?from=500&limit=500",
    ]);
    expect(within(history).getAllByText("Created")).toHaveLength(1);
  });

  it("history_resumes_after_invalidation", async () => {
    siteSeq = 3000;
    const stream = pushableStream();
    let release: (r: Response) => void = () => undefined;
    const full = Array.from({ length: 500 }, (_, i) =>
      logRow(1000 + i, {
        kind: "ticked",
        changed: i === 7 ? ["HOT-1"] : [],
        outcome: { result: "ok" },
        rechecks: [],
      }),
    );
    let held = 0;
    const { seen } = mockFetch(
      stream.route,
      (req) => {
        if (!req.url.startsWith("/api/sites/s1/events?")) return undefined;
        const from = Number(
          new URL(req.url, "http://x").searchParams.get("from"),
        );
        if (from === 1000) return json(200, full);
        held += 1;
        // The first read past the full page is held until after the invalidation.
        if (held === 1)
          return new Promise<Response>((resolve) => (release = resolve));
        return json(200, []);
      },
      ...siteRoutes(),
    );
    await openDetail();
    await waitFor(() => expect(held).toBe(1));
    stream.push(frame(41, "ticked"));
    // The new read resumes after the page already read; it does not start over.
    await waitFor(() => expect(held).toBe(2));
    release(json(200, []));
    const history = await screen.findByRole("region", { name: "History" });
    expect(
      await within(history).findByText("Changed by the site clock"),
    ).toBeInTheDocument();
    expect(
      eventReads(seen).filter((u) => u.includes("from=1000")),
    ).toHaveLength(1);
    expect(
      eventReads(seen).filter((u) => u.includes("from=1500")),
    ).toHaveLength(2);
  });
  it("picked_space_follows_model_refetch", async () => {
    const stream = pushableStream();
    const moved = box(0, 0, 4, 12, 12, 8);
    let shape: unknown = PLANT_SHAPE;
    const { seen } = mockFetch(
      stream.route,
      on("GET", "/api/sites/s1/model", () =>
        json(200, {
          ...model,
          spaces: model.spaces.map((sp) =>
            sp.id === "L2-plant" ? { ...sp, shape } : sp,
          ),
        }),
      ),
      on("POST", "/api/sites/s1/permits", () =>
        json(
          201,
          recorded({
            kind: "permit_created",
            permit: "HOT-2",
            permit_type: "core/hot-work",
            holder: "u-alice",
            volume: moved,
            window: { start: "", end: null },
            outcome: { result: "ok" },
          }),
        ),
      ),
      ...siteRoutes(),
    );
    const user = userEvent.setup();
    renderApp("/sites/s1/permits");
    await user.click(await screen.findByRole("button", { name: "New permit" }));
    const form = await screen.findByRole("form", { name: "New permit" });
    await user.selectOptions(
      await within(form).findByLabelText("Space"),
      "L2-plant",
    );
    const modelReads = () =>
      seen.filter((r) => r.url === "/api/sites/s1/model").length;
    const before = modelReads();
    shape = moved;
    stream.push(frame(41, "packs_activated"));
    await waitFor(() => expect(modelReads()).toBeGreaterThan(before));
    await user.click(
      within(form).getByRole("button", { name: "Create permit" }),
    );
    await waitFor(() =>
      expect(posts(seen, "/api/sites/s1/permits")).toHaveLength(1),
    );
    expect(
      (posts(seen, "/api/sites/s1/permits")[0]?.body as { volume: unknown })
        .volume,
    ).toEqual(moved);
  });
});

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
    return new Response(body, {
      status: 200,
      headers: { "Content-Type": "text/event-stream" },
    });
  };
  return { route, push: (text: string) => push(text) };
}

function frame(seq: number, kind: string) {
  return `id: ${seq}\nevent: ${kind}\ndata: ${JSON.stringify({ kind })}\n\n`;
}

function logRow(seq: number, event: Record<string, unknown>) {
  return {
    seq,
    kind: event.kind,
    recorded_at: "2026-11-23T09:00:00Z",
    hash: "h",
    event: { now: "2026-11-23T09:00:00Z", ...event },
  };
}

function eventReads(seen: SeenRequest[]): string[] {
  return seen
    .filter((r) => r.url.startsWith("/api/sites/s1/events?"))
    .map((r) => r.url);
}
