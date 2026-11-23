import { screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { TOKEN_KEY } from "../api/auth";
import { copy } from "../copy";
import { json, mockFetch, on, renderApp } from "../test/harness";
import { PLANT_SHAPE, recorded, siteRoutes } from "../override/fixtures";

// The 3D view is not under test here (WebGL is not available in jsdom).
vi.mock("../map/Scene3D", () => ({ default: () => <div data-testid="scene3d" /> }));

const areas = [
  {
    area: "EVAC-1",
    label: "Plant room evacuated",
    volume: PLANT_SHAPE,
    window: { start: "2026-11-23T09:00:00Z", end: null },
  },
];

beforeEach(() => {
  sessionStorage.setItem(TOKEN_KEY, "tok");
});

async function region() {
  return screen.findByRole("region", { name: "Closed areas" });
}

describe("area controls", () => {
  it("area_controls_hidden_without_role", async () => {
    mockFetch(on("GET", "/api/sites/s1/areas", () => json(200, areas)), ...siteRoutes({ roles: ["requester"] }));
    renderApp("/sites/s1/areas");
    await screen.findByText(copy.areas.notAllowed);
    expect(screen.queryByRole("region", { name: "Closed areas" })).toBeNull();
  });

  it("areas_screen_waits_for_roles_before_refusing", async () => {
    // The site query never answers: no "not allowed" until the roles are known.
    mockFetch(
      (req) => (req.url === "/api/sites/s1" ? new Promise<Response>(() => {}) : undefined),
      on("GET", "/api/sites/s1/areas", () => json(200, areas)),
      ...siteRoutes({ roles: ["requester"] }),
    );
    renderApp("/sites/s1/areas");
    expect(await screen.findByText(copy.shell.loadingSite)).toBeInTheDocument();
    expect(screen.queryByText(copy.areas.notAllowed)).toBeNull();
  });

  it("close_area_sends_volume_and_window", async () => {
    const { seen } = mockFetch(
      on("POST", "/api/sites/s1/areas", (req) =>
        json(
          201,
          recorded({
            kind: "area_closed",
            ...(req.body as object),
            outcome: { result: "ok" },
            rechecks: [],
          }),
        ),
      ),
      on("GET", "/api/sites/s1/areas", () => json(200, [])),
      ...siteRoutes({ roles: ["area-authority"] }),
    );
    const user = userEvent.setup();
    renderApp("/sites/s1/areas");
    const r = within(await region());
    expect(await r.findByText("No areas are closed.")).toBeInTheDocument();

    // Nothing is sent until the form is complete.
    await user.click(r.getByRole("button", { name: "Close area" }));
    expect(r.getByText("Enter an area id.")).toBeInTheDocument();
    expect(r.getByText("Enter a label.")).toBeInTheDocument();
    expect(r.getByText("Choose a space or enter a box.")).toBeInTheDocument();

    await user.type(r.getByLabelText("Area id"), "EVAC-1");
    await user.type(r.getByLabelText("Label"), "Plant room evacuated");
    const space = r.getByLabelText("Space");
    await waitFor(() => expect(within(space).getAllByRole("option").length).toBeGreaterThan(1));
    await user.selectOptions(space, "L2-plant");
    const from = r.getByLabelText("From");
    await user.clear(from);
    await user.type(from, "2026-11-23T09:00");
    await user.type(r.getByLabelText("Until (optional)"), "2026-11-23T12:30");
    await user.click(r.getByRole("button", { name: "Close area" }));

    await r.findByText("Done");
    const sent = seen.filter((q) => q.method === "POST" && q.url === "/api/sites/s1/areas");
    expect(sent).toHaveLength(1);
    expect(sent[0]?.body).toEqual({
      area: "EVAC-1",
      label: "Plant room evacuated",
      volume: PLANT_SHAPE,
      window: {
        start: new Date("2026-11-23T09:00").toISOString().replace(/\.\d{3}Z$/, "Z"),
        end: new Date("2026-11-23T12:30").toISOString().replace(/\.\d{3}Z$/, "Z"),
      },
    });
  });

  it("close_area_open_ended_and_refusal_shown", async () => {
    const { seen } = mockFetch(
      on("POST", "/api/sites/s1/areas", (req) =>
        json(
          201,
          recorded({
            kind: "area_closed",
            ...(req.body as object),
            outcome: { result: "error", error: "Forbidden" },
            rechecks: [],
          }),
        ),
      ),
      on("GET", "/api/sites/s1/areas", () => json(200, [])),
      ...siteRoutes({ roles: ["site-admin"] }),
    );
    const user = userEvent.setup();
    renderApp("/sites/s1/areas");
    const r = within(await region());
    await user.type(r.getByLabelText("Area id"), "EVAC-2");
    await user.type(r.getByLabelText("Label"), "Riser");
    await user.click(r.getByRole("radio", { name: "Numeric box" }));
    for (const [name, v] of [
      ["Min x", "0"],
      ["Min y", "0"],
      ["Min z", "0"],
      ["Max x", "1"],
      ["Max y", "2"],
      ["Max z", "3"],
    ] as const) {
      await user.type(r.getByLabelText(name), v);
    }
    await user.click(r.getByRole("button", { name: "Close area" }));
    expect(await r.findByText("Your roles do not allow this.")).toBeInTheDocument();
    expect(r.getByText("This refusal is recorded in the site log.")).toBeInTheDocument();
    const body = seen.find((q) => q.method === "POST")?.body as { window: Record<string, unknown>; volume: unknown };
    expect(body.volume).toEqual({ type: "box", min: { x: 0, y: 0, z: 0 }, max: { x: 1, y: 2, z: 3 } });
    expect(body.window).not.toHaveProperty("end");
  });

  it("reopen_area_lists_closed_areas", async () => {
    let open = areas;
    const { seen } = mockFetch(
      on("DELETE", "/api/sites/s1/areas/EVAC-1", () => {
        open = [];
        return json(201, recorded({ kind: "area_reopened", area: "EVAC-1", outcome: { result: "ok" }, rechecks: [] }));
      }),
      on("GET", "/api/sites/s1/areas", () => json(200, open)),
      ...siteRoutes({ roles: ["site-admin"] }),
    );
    const user = userEvent.setup();
    renderApp("/sites/s1/areas");
    const r = within(await region());
    const list = await r.findByRole("list", { name: "Closed areas" });
    const item = within(list).getByRole("listitem");
    expect(item).toHaveTextContent("Plant room evacuated");
    expect(item).toHaveTextContent("EVAC-1");
    expect(await within(item).findByText("Level 2 plant room")).toBeInTheDocument();

    await user.click(within(item).getByRole("button", { name: "Reopen Plant room evacuated" }));
    await user.click(within(item).getByRole("button", { name: "Reopen" }));
    await r.findByText("Done");
    expect(seen.filter((q) => q.method === "DELETE")).toHaveLength(1);
    expect(await r.findByText("No areas are closed.")).toBeInTheDocument();
  });

  it("reopen_requires_confirmation", async () => {
    const { seen } = mockFetch(
      on("DELETE", "/api/sites/s1/areas/EVAC-1", () =>
        json(201, recorded({ kind: "area_reopened", area: "EVAC-1", outcome: { result: "ok" }, rechecks: [] })),
      ),
      on("GET", "/api/sites/s1/areas", () => json(200, areas)),
      ...siteRoutes({ roles: ["area-authority"] }),
    );
    const deletes = () => seen.filter((q) => q.method === "DELETE").length;
    const user = userEvent.setup();
    renderApp("/sites/s1/areas");
    const r = within(await region());
    const item = within(within(await r.findByRole("list", { name: "Closed areas" })).getByRole("listitem"));
    const start = item.getByRole("button", { name: "Reopen Plant room evacuated" });

    // The first click only asks; "Keep closed" has focus and sends nothing.
    await user.click(start);
    const ask = item.getByRole("group", {
      name: "Reopen Plant room evacuated? Its spaces become available for work again.",
    });
    expect(within(ask).getByRole("button", { name: "Keep closed" })).toHaveFocus();
    await user.click(within(ask).getByRole("button", { name: "Keep closed" }));
    expect(item.queryByRole("group")).toBeNull();
    expect(item.getByRole("button", { name: "Reopen Plant room evacuated" })).toHaveFocus();

    // Escape cancels too.
    await user.click(item.getByRole("button", { name: "Reopen Plant room evacuated" }));
    await user.keyboard("{Escape}");
    expect(item.queryByRole("group")).toBeNull();
    expect(deletes()).toBe(0);

    // Only the confirm sends the reopen.
    await user.click(item.getByRole("button", { name: "Reopen Plant room evacuated" }));
    await user.click(item.getByRole("button", { name: "Reopen" }));
    await r.findByText("Done");
    expect(deletes()).toBe(1);
  });
});

describe("close area start", () => {
  afterEach(() => {
    vi.useRealTimers();
  });

  it("close_area_default_start_is_now", async () => {
    const NOW = Date.parse("2026-11-23T09:00:40Z");
    vi.useFakeTimers({ toFake: ["Date"] });
    vi.setSystemTime(NOW);
    const { seen } = mockFetch(
      on("POST", "/api/sites/s1/areas", (req) =>
        json(201, recorded({ kind: "area_closed", ...(req.body as object), outcome: { result: "ok" }, rechecks: [] })),
      ),
      on("GET", "/api/sites/s1/areas", () => json(200, [])),
      ...siteRoutes({ roles: ["site-admin"] }),
    );
    const user = userEvent.setup();
    renderApp("/sites/s1/areas");
    const r = within(await region());
    // Shown: this minute (not the next one).
    const shown = new Date(Math.floor(NOW / 60_000) * 60_000);
    const p = (n: number) => String(n).padStart(2, "0");
    expect(r.getByLabelText("From")).toHaveValue(
      `${shown.getFullYear()}-${p(shown.getMonth() + 1)}-${p(shown.getDate())}T${p(shown.getHours())}:${p(shown.getMinutes())}`,
    );
    await user.type(r.getByLabelText("Area id"), "EVAC-3");
    await user.type(r.getByLabelText("Label"), "Riser");
    const space = r.getByLabelText("Space");
    await waitFor(() => expect(within(space).getAllByRole("option").length).toBeGreaterThan(1));
    await user.selectOptions(space, "L2-plant");
    vi.setSystemTime(NOW + 5_000);
    await user.click(r.getByRole("button", { name: "Close area" }));
    await r.findByText("Done");
    const body = seen.find((q) => q.method === "POST")?.body as { window: Record<string, unknown> };
    // Sent: the time of sending.
    expect(body.window).toEqual({ start: "2026-11-23T09:00:45Z" });
    // The form is cleared for the next closure, the volume included.
    expect(r.getByLabelText("Area id")).toHaveValue("");
    expect(r.getByLabelText("Label")).toHaveValue("");
    expect(r.getByLabelText("Space")).toHaveValue("");
  });
});
