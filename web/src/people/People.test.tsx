import { act, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { TOKEN_KEY } from "../api/auth";
import { json, mockFetch, on, renderApp, type Route, type SeenRequest } from "../test/harness";

const TICKET = "ticket-1";
const PASSWORD = "test-only password";
const DAY = 24 * 60 * 60 * 1000;

/** The UTC day `days` from today, as the server reads days. */
const dayFromToday = (days: number) => new Date(Date.now() + days * DAY).toISOString().slice(0, 10);

const box = { type: "box", min: { x: 0, y: 0, z: 0 }, max: { x: 10, y: 10, z: 4 } };
const model = {
  site: "s1",
  name: "Demo building",
  seq: 3,
  spaces: [
    { id: "L1", name: "Level 1", parent: null, level: true, tags: [], shape: box },
    { id: "L1-plant", name: "Plant room", parent: "L1", level: false, tags: [], shape: box },
  ],
};

const courses = [
  { id: "gas-testing", name: "Gas testing", valid_for_months: 36 },
  { id: "permit-issuer", name: "Permit issuer authorisation", valid_for_months: 24 },
  { id: "fire-watch", name: "Fire watch", valid_for_months: 36 },
  { id: "hot-work", name: "Hot work", valid_for_months: 36 },
];

function record(id: string, course: string, extra: Record<string, unknown> = {}) {
  return {
    id,
    course,
    passed_on: "2025-01-10",
    expires_on: "2099-01-09",
    state: "current",
    certificate: null,
    recorded_by: "u-cara",
    recorded_at: "2025-01-10T09:00:00Z",
    withdrawn: null,
    ...extra,
  };
}

const ACTIONS = ["record_training", "withdraw_training", "record_gas_test"];
const statements = ACTIONS.map((action, i) => ({
  id: `${action}-stmt`,
  action,
  version: 1,
  text: `Statement text for ${action}.`,
  hash: String(i).repeat(64),
  pack: "fm",
}));

const gasView = {
  gases: [{ id: "lel", name: "Flammable gas", unit: "% LEL", low: null, high: { value: "10", inclusive: false } }],
  mark_floor: false,
  spaces: [{ space: "L1-plant", floor: false, state: "never_tested", until: null, since: null, sources: [], tags: [], latest_test: null }],
  tests: [],
  reports: [],
};

let roles: string[];
let peopleView: { courses: typeof courses; people: unknown[] };
let peopleAnswer: () => Response;

function gary(training: unknown[]) {
  return {
    actor: "u-gary",
    name: "Gary",
    roles: [{ role: "gas-tester", usable: false, missing: ["gas-testing"] }],
    training,
  };
}

type RoleUse = { role: string; usable: boolean; missing: string[] };

function alice(training: unknown[] = [], aliceRoles: RoleUse[] = [{ role: "competency-assessor", usable: true, missing: [] }]) {
  return { actor: "u-alice", name: "Alice", roles: aliceRoles, training };
}

function siteRoutes(): Route[] {
  return [
    on("GET", "/api/whoami", () => json(200, { actor: "u-alice", account: "acc-1" })),
    on("GET", "/api/sites", () => json(200, [{ site: "s1", roles_of_caller: roles }])),
    on("GET", "/api/sites/s1", () => json(200, { site: "s1", seq: 3, packs: [], roles_of_caller: roles })),
    on("GET", "/api/sites/s1/model", () => json(200, model)),
    on("GET", "/api/sites/s1/members", () =>
      json(200, [
        { actor: "u-alice", name: "Alice", roles },
        { actor: "u-gary", name: "Gary", roles: ["gas-tester"] },
        { actor: "u-cara", name: "Cara", roles: ["competency-assessor"] },
      ]),
    ),
    on("GET", "/api/sites/s1/statements", () => json(200, statements)),
    on("GET", "/api/sites/s1/people", () => peopleAnswer()),
    on("GET", "/api/sites/s1/gas", () => json(200, gasView)),
    on("GET", "/api/sites/s1/permits", () => json(200, [])),
    on("GET", "/api/sites/s1/areas", () => json(200, [])),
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

function recorded(event: Record<string, unknown>, extra: Record<string, unknown> = {}) {
  return {
    seq: 40,
    event: { now: "2026-11-23T10:00:00Z", by: "u-alice", outcome: { result: "ok" }, signature: null, ...event },
    ...extra,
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
  roles = ["competency-assessor"];
  peopleView = { courses, people: [alice(), gary([])] };
  peopleAnswer = () => json(200, peopleView);
});

describe("people and training", () => {
  it("people_screen_shows_training_states", async () => {
    peopleView = {
      courses,
      people: [
        alice(),
        gary([
          record("TR-1", "gas-testing", { passed_on: "2017-03-04", expires_on: "2020-03-03", state: "expired" }),
          record("TR-2", "fire-watch", { expires_on: dayFromToday(10), state: "expiring", certificate: "FW-881" }),
          record("TR-3", "hot-work", {
            state: "withdrawn",
            withdrawn: { by: "u-cara", at: "2026-11-02T08:00:00Z", reason: "After the incident" },
          }),
          record("TR-4", "permit-issuer", { expires_on: "2099-01-09" }),
        ]),
      ],
    };
    mockFetch(...siteRoutes());
    renderApp("/sites/s1/people");
    // Everyone with a site role finds the screen in the sidebar.
    expect(await screen.findByRole("link", { name: "People" })).toHaveAttribute("href", "/sites/s1/people");
    const card = await screen.findByRole("region", { name: "Gary" });
    expect(within(card).getByText("Expired on 3 March 2020")).toBeInTheDocument();
    expect(within(card).getByText("Expires in 10 days")).toBeInTheDocument();
    expect(within(card).getByText("Withdrawn on 2 November 2026")).toBeInTheDocument();
    expect(within(card).getByText("Why: After the incident")).toBeInTheDocument();
    expect(within(card).getByText("Current until 9 January 2099")).toBeInTheDocument();
    expect(within(card).getByText(/Certificate FW-881/)).toBeInTheDocument();
    // The role whose course is not current, and why.
    expect(within(card).getByText("Missing for gas tester: Gas testing")).toBeInTheDocument();
    expect(within(card).getByText("gas tester (can't be used)")).toBeInTheDocument();
    // The assessor may withdraw every record that still counts or ran out, not a withdrawn one.
    expect(within(card).getAllByRole("button", { name: /^Withdraw training/ })).toHaveLength(3);
    // Nobody is offered their own records.
    const mine = screen.getByRole("region", { name: /^Alice/ });
    expect(within(mine).queryByRole("button", { name: /^Withdraw training/ })).toBeNull();
    expect(screen.getByRole("form", { name: "Record training" })).toBeInTheDocument();
  });

  it("record_state_follows_the_client_clock", async () => {
    // The server said current when it answered, but the last day has passed.
    peopleView = {
      courses,
      people: [alice(), gary([record("TR-1", "gas-testing", { expires_on: dayFromToday(-1), state: "current" })])],
    };
    mockFetch(...siteRoutes());
    renderApp("/sites/s1/people");
    const card = await screen.findByRole("region", { name: "Gary" });
    expect(within(card).getByText(/^Expired on/)).toBeInTheDocument();
    expect(within(card).queryByText(/^Current until/)).toBeNull();
  });

  it("role_not_shown_usable_after_its_course_lapses_on_the_client_clock", async () => {
    // The server said gas tester was usable when it answered; the gas
    // testing record has run out since. The badge must not read usable.
    peopleView = {
      courses,
      people: [
        alice(),
        {
          actor: "u-gary",
          name: "Gary",
          roles: [{ role: "gas-tester", usable: true, missing: [] }],
          training: [record("TR-1", "gas-testing", { expires_on: dayFromToday(-1), state: "current" })],
        },
      ],
    };
    mockFetch(...siteRoutes());
    renderApp("/sites/s1/people");
    const card = await screen.findByRole("region", { name: "Gary" });
    expect(within(card).getByText(/^Expired on/)).toBeInTheDocument();
    expect(within(card).queryByText("gas tester")).toBeNull();
    expect(within(card).getByText("gas tester (being rechecked)")).toBeInTheDocument();
    expect(within(card).getByText(/^A course ran out since this was read/)).toBeInTheDocument();
  });

  it("people_reread_when_a_record_runs_out", async () => {
    // Two seconds before a record's last day ends (UTC): the view is re-read
    // at that moment, not only on the minute refetch.
    vi.useFakeTimers({ shouldAdvanceTime: true });
    vi.setSystemTime(Date.UTC(2026, 11, 6, 23, 59, 58));
    const gasTester = (usable: boolean, state: string) => ({
      actor: "u-gary",
      name: "Gary",
      roles: [{ role: "gas-tester", usable, missing: usable ? [] : ["gas-testing"] }],
      training: [record("TR-1", "gas-testing", { expires_on: "2026-12-06", state })],
    });
    peopleView = { courses, people: [alice(), gasTester(true, "expiring")] };
    const { seen } = mockFetch(...siteRoutes());
    renderApp("/sites/s1/people");
    const card = await screen.findByRole("region", { name: "Gary" });
    expect(within(card).getByText("gas tester")).toBeInTheDocument();
    const reads = () => seen.filter((r) => r.url === "/api/sites/s1/people").length;
    const before = reads();
    peopleView = { courses, people: [alice(), gasTester(false, "expired")] };
    await act(async () => {
      vi.advanceTimersByTime(3_000);
    });
    await waitFor(() => expect(reads()).toBeGreaterThan(before));
    expect(await within(card).findByText("gas tester (can't be used)")).toBeInTheDocument();
    expect(within(card).getByText("Missing for gas tester: Gas testing")).toBeInTheDocument();
  });

  it("training_actions_hidden_from_other_roles", async () => {
    roles = ["gas-tester"];
    peopleView = { courses, people: [alice(), gary([record("TR-1", "gas-testing")])] };
    mockFetch(...siteRoutes());
    renderApp("/sites/s1/people");
    const card = await screen.findByRole("region", { name: "Gary" });
    expect(within(card).getByText(/^Current until/)).toBeInTheDocument();
    expect(screen.queryByRole("form", { name: "Record training" })).toBeNull();
    expect(screen.queryByRole("button", { name: /^Withdraw training/ })).toBeNull();
  });

  it("record_training_form_defaults_expiry", async () => {
    const { seen } = mockFetch(
      on("POST", "/api/sites/s1/training", () =>
        json(201, recorded({ kind: "training_recorded", actor: "u-gary", course: "gas-testing", record: "TR-1" })),
      ),
      ...siteRoutes(),
    );
    const user = userEvent.setup();
    renderApp("/sites/s1/people");
    const form = await screen.findByRole("form", { name: "Record training" });
    // Yourself is never offered: the server refuses self-recording.
    const person = within(form).getByLabelText("Person");
    expect(within(person).queryByRole("option", { name: "Alice" })).toBeNull();
    await user.selectOptions(person, "u-gary");
    // Passed today by default.
    const passed = within(form).getByLabelText("Date passed");
    expect(passed).toHaveValue(dayFromToday(0));
    await user.selectOptions(within(form).getByLabelText("Course"), "gas-testing");
    // The pass day plus 36 months, less a day; a 29 February clamps first.
    await user.clear(passed);
    await user.type(passed, "2024-02-29");
    const expires = within(form).getByLabelText("Last day it counts");
    expect(expires).toHaveValue("2027-02-27");
    // Another course: its own validity (24 months).
    await user.selectOptions(within(form).getByLabelText("Course"), "permit-issuer");
    expect(expires).toHaveValue("2026-02-27");
    // A later day than the course allows is stopped before signing.
    await user.clear(expires);
    await user.type(expires, "2026-03-01");
    await user.type(within(form).getByLabelText("Certificate reference"), "PI-2024-07");
    await user.click(within(form).getByRole("button", { name: "Continue to sign" }));
    expect(await within(form).findByRole("alert")).toHaveTextContent("The last day can't be later than 27 February 2026.");
    expect(screen.queryByRole("dialog")).toBeNull();
    // Back to the course's default: sent without an expiry (the server's default).
    await user.selectOptions(within(form).getByLabelText("Course"), "gas-testing");
    expect(expires).toHaveValue("2027-02-27");
    await user.click(within(form).getByRole("button", { name: "Continue to sign" }));
    expect(await screen.findByRole("dialog", { name: "Sign: record training" })).toBeInTheDocument();
    await signDialog(user);
    await waitFor(() => expect(posts(seen, "/api/sites/s1/training")).toHaveLength(1));
    expect(posts(seen, "/api/sites/s1/training")[0]?.body).toEqual({
      actor: "u-gary",
      course: "gas-testing",
      passed_on: "2024-02-29",
      certificate: "PI-2024-07",
      signing_ticket: TICKET,
      statement_hash: "0".repeat(64),
    });
  });

  it("withdraw_dialog_survives_the_refetch", async () => {
    const stream = liveStream();
    peopleView = { courses, people: [alice(), gary([record("TR-1", "gas-testing")])] };
    const { seen } = mockFetch(
      stream.route,
      on("POST", "/api/sites/s1/training/TR-1/withdraw", () =>
        json(201, recorded({ kind: "training_withdrawn", record: "TR-1" })),
      ),
      ...siteRoutes(),
    );
    const user = userEvent.setup();
    renderApp("/sites/s1/people");
    const card = await screen.findByRole("region", { name: "Gary" });
    await user.click(within(card).getByRole("button", { name: /^Withdraw training/ }));
    const panel = await screen.findByRole("form", { name: "Withdraw training" });
    expect(screen.getByText("Withdraw TR-1: Gas testing, Gary")).toBeInTheDocument();
    // The reason field takes focus.
    const reason = within(panel).getByLabelText("Why is it withdrawn?");
    expect(reason).toHaveFocus();
    await user.click(within(panel).getByRole("button", { name: "Continue to sign" }));
    expect(await within(panel).findByRole("alert")).toHaveTextContent("Enter why the training is withdrawn.");
    await user.type(reason, "After the incident");
    await user.click(within(panel).getByRole("button", { name: "Continue to sign" }));
    const dialog = await signDialog(user);
    expect(await within(dialog).findByRole("heading", { name: "Done" })).toBeInTheDocument();
    expect(posts(seen, "/api/sites/s1/training/TR-1/withdraw")[0]?.body).toEqual({
      reason: "After the incident",
      signing_ticket: TICKET,
      statement_hash: "1".repeat(64),
    });
    // The live feed says it was withdrawn: the record's button goes while the outcome is open.
    peopleView = {
      courses,
      people: [
        alice(),
        gary([
          record("TR-1", "gas-testing", {
            state: "withdrawn",
            withdrawn: { by: "u-alice", at: "2026-11-23T10:00:00Z", reason: "After the incident" },
          }),
        ]),
      ],
    };
    await act(async () => {
      stream.push(`id: 41\nevent: training_withdrawn\ndata: ${JSON.stringify({ kind: "training_withdrawn" })}\n\n`);
    });
    await waitFor(() => expect(within(card).getByText(/^Withdrawn on/)).toBeInTheDocument());
    expect(within(card).queryByRole("button", { name: /^Withdraw training/ })).toBeNull();
    expect(screen.getByRole("dialog")).toBe(dialog);
    expect(within(dialog).getByRole("heading", { name: "Done" })).toBeInTheDocument();
    await user.click(within(dialog).getByRole("button", { name: "Close" }));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(screen.queryByRole("form", { name: "Withdraw training" })).toBeNull();
  });

  it("failed_people_fetch_is_shown", async () => {
    peopleAnswer = () => json(500, { error: "internal", message: "boom" });
    mockFetch(...siteRoutes());
    renderApp("/sites/s1/people");
    expect(await screen.findByText(/^People could not be loaded/)).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Try again" })).toBeInTheDocument();
  });

  it("refusal_names_the_expired_course", async () => {
    roles = ["gas-tester"];
    peopleView = {
      courses,
      people: [
        alice(
          [record("TR-1", "gas-testing", { passed_on: "2023-03-04", expires_on: "2026-03-03", state: "expired" })],
          [{ role: "gas-tester", usable: false, missing: ["gas-testing"] }],
        ),
      ],
    };
    mockFetch(
      on("POST", "/api/sites/s1/gas-tests", () =>
        json(
          201,
          recorded(
            {
              kind: "gas_test_recorded",
              space: "L1-plant",
              readings: { lel: "0" },
              instrument: "Detector 7",
              test: null,
              rechecks: [],
              outcome: { result: "error", error: "TrainingNotCurrent" },
            },
            { refusal: { error: "TrainingNotCurrent", role: "gas-tester", courses: ["gas-testing"] } },
          ),
        ),
      ),
      ...siteRoutes(),
    );
    const user = userEvent.setup();
    renderApp("/sites/s1/gas");
    const form = await screen.findByRole("form", { name: "Record gas test" });
    await user.selectOptions(within(form).getByLabelText("Space"), "L1-plant");
    await user.type(within(form).getByLabelText("Instrument"), "Detector 7");
    await user.type(within(form).getByLabelText(/^Flammable gas/), "0");
    await user.click(within(form).getByRole("button", { name: "Continue to sign" }));
    const dialog = await signDialog(user);
    expect(
      await within(dialog).findByRole("heading", { name: "Not allowed: your training for this role is not current." }),
    ).toBeInTheDocument();
    // The course in plain words, with the day it ran out.
    expect(await within(dialog).findByText("Your gas testing training expired on 3 March 2026")).toBeInTheDocument();
    expect(within(dialog).getByText("Needed for the gas tester role.")).toBeInTheDocument();
    await user.click(within(dialog).getByRole("button", { name: "Close" }));
    // The form's last outcome says it too.
    expect(await within(form.parentElement as HTMLElement).findByText("Your gas testing training expired on 3 March 2026")).toBeInTheDocument();
  });

  it("me_shows_expiring_training", async () => {
    roles = ["fire-watch"];
    peopleView = {
      courses,
      people: [
        alice(
          [
            record("TR-1", "fire-watch", { expires_on: dayFromToday(12), state: "expiring" }),
            record("TR-2", "hot-work", { expires_on: "2099-01-09" }),
          ],
          [{ role: "fire-watch", usable: true, missing: [] }],
        ),
      ],
    };
    mockFetch(...siteRoutes());
    renderApp("/sites/s1/me");
    const training = await screen.findByRole("region", { name: "Your training" });
    expect(await within(training).findByText("Fire watch")).toBeInTheDocument();
    expect(within(training).getByText("Expires in 12 days")).toBeInTheDocument();
    expect(within(training).getByText("Current until 9 January 2099")).toBeInTheDocument();
    // Every link to People goes to the screen (the Me card's and the sidebar's).
    for (const link of screen.getAllByRole("link", { name: "People" })) {
      expect(link).toHaveAttribute("href", "/sites/s1/people");
    }
    expect(screen.getAllByRole("link", { name: "People" }).length).toBeGreaterThan(1);
  });

  it("me_rechecks_roles_after_a_lapse_on_the_client_clock", async () => {
    roles = ["fire-watch"];
    peopleView = {
      courses,
      people: [
        alice(
          [record("TR-1", "fire-watch", { expires_on: dayFromToday(-1), state: "current" })],
          [{ role: "fire-watch", usable: true, missing: [] }],
        ),
      ],
    };
    mockFetch(...siteRoutes());
    renderApp("/sites/s1/me");
    const training = await screen.findByRole("region", { name: "Your training" });
    expect(await within(training).findByText(/^Expired on/)).toBeInTheDocument();
    expect(within(training).getByText(/^A course ran out since this was read/)).toBeInTheDocument();
  });

  it("me_shows_a_course_missing_for_a_role", async () => {
    roles = ["gas-tester"];
    peopleView = {
      courses,
      people: [alice([], [{ role: "gas-tester", usable: false, missing: ["gas-testing"] }])],
    };
    mockFetch(...siteRoutes());
    renderApp("/sites/s1/me");
    const training = await screen.findByRole("region", { name: "Your training" });
    expect(await within(training).findByText("Gas testing")).toBeInTheDocument();
    expect(within(training).getByText("Missing for gas tester")).toBeInTheDocument();
  });
});
