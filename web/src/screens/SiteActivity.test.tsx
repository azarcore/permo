import { screen, within } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";

import { TOKEN_KEY } from "../api/auth";
import { copy } from "../copy";
import { json, mockFetch, on, renderApp, type Route, type SeenRequest } from "../test/harness";
import { AVATAR_PALETTE } from "./overviewText";

/** The element at `i` (a test fails loudly when it is missing). */
function at<T>(list: readonly T[], i: number): T {
  const v = list[i];
  if (v === undefined) throw new Error(`nothing at ${i}`);
  return v;
}

const ANA = "actor-ana";
const OLGA = "actor-olga";
const STRANGER = "0f3c9a7e-55aa-4b1e-9d1c-123456789abc";

const box = { type: "box", min: { x: 0, y: 0, z: 0 }, max: { x: 1, y: 1, z: 1 } };
const ok = { result: "ok" };
const refused = { result: "error", error: "forbidden" };

function row(seq: number, event: Record<string, unknown>) {
  return { seq, kind: event.kind, recorded_at: `2026-11-23T08:${String(seq).padStart(2, "0")}:00Z`, event };
}

function routes(head: number, events: unknown[]): Route[] {
  return [
    on("GET", "/api/whoami", () => json(200, { actor: ANA, account: "acct" })),
    on("GET", "/api/sites", () => json(200, [{ site: "s1", roles_of_caller: ["requester"] }])),
    on("GET", "/api/sites/s1", () => json(200, { site: "s1", seq: head, packs: [], roles_of_caller: ["requester"] })),
    on("GET", "/api/sites/s1/permits", () => json(200, [])),
    on("GET", "/api/sites/s1/areas", () => json(200, [])),
    on("GET", "/api/sites/s1/members", () =>
      json(200, [
        { actor: ANA, name: "Ana Reyes", roles: [] },
        { actor: OLGA, name: "Olga", roles: [] },
      ]),
    ),
    on("GET", "/api/sites/s1/model", () => json(200, { site: "s1", name: "B", seq: head, spaces: [] })),
    on("GET", "/api/sites/s1/catalog", () =>
      json(200, { seq: head, work_types: [], permit_types: [], controls: [], override: null }),
    ),
    (req) => {
      if (!req.url.startsWith("/api/sites/s1/events?")) return undefined;
      const q = new URL(req.url, "http://x").searchParams;
      const from = Number(q.get("from"));
      const limit = Number(q.get("limit"));
      return json(
        200,
        events.filter((e) => (e as { seq: number }).seq >= from).slice(0, limit),
      );
    },
  ];
}

const isEvents = (r: SeenRequest) => r.url.startsWith("/api/sites/s1/events?");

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

describe("SiteActivity", () => {
  it("activity_lists_latest_events_in_plain_words", async () => {
    const events = [
      row(1, { kind: "permit_created", by: ANA, permit: "P-0", permit_type: "x", holder: ANA, volume: box, window: { start: "2026-11-23T08:00:00Z", end: null }, now: "2026-11-23T08:00:00Z", outcome: ok }),
      row(2, { kind: "permit_created", by: ANA, permit: "P-1", permit_type: "x", holder: ANA, volume: box, window: { start: "2026-11-23T08:00:00Z", end: null }, now: "2026-11-23T08:00:00Z", outcome: ok }),
      row(3, { kind: "permit_transitioned", by: OLGA, permit: "P-1", transition: { name: "approve" }, now: "x", outcome: ok, decision: null, rechecks: [], signature: null }),
      // A check is a question asked, not a change on site; a tick that changed nothing is noise.
      row(4, { kind: "check_recorded", by: ANA, work_type: "w", volume: box, window: { start: "x", end: null }, now: "x", decision: {} }),
      row(5, { kind: "ticked", now: "x", changed: [], outcome: ok, rechecks: [] }),
      row(6, { kind: "control_confirmed", by: ANA, permit: "P-1", control: "fire-watch", now: "x", outcome: ok, signature: null }),
      row(7, { kind: "area_closed", by: OLGA, area: "A-1", label: "Scaffold", volume: box, window: { start: "x", end: null }, now: "x", outcome: ok, rechecks: [] }),
      row(8, { kind: "permit_overridden", by: OLGA, permit: "P-1", reason: "Leak", category: "fire", duration_minutes: 30, now: "x", outcome: ok, signature: null, rechecks: [] }),
      row(9, { kind: "ticked", now: "x", changed: ["P-1"], outcome: ok, rechecks: [] }),
      row(10, { kind: "permit_transitioned", by: ANA, permit: "P-1", transition: { name: "issue" }, now: "x", outcome: ok, decision: null, rechecks: [], signature: null }),
    ];
    const { seen } = mockFetch(...routes(10, events));
    renderApp("/sites/s1");
    const card = await screen.findByRole("region", { name: copy.overview.today });
    const items = await within(card).findAllByRole("listitem");
    // The latest six changes, newest first.
    expect(items).toHaveLength(6);
    // One sentence per event (the time on the line below).
    const said = items.map((li) => li.querySelector("p")?.textContent);
    expect(said).toEqual([
      "Ana Reyes issued P-1",
      "The site clock updated P-1",
      "Olga overrode P-1",
      "Olga closed area Scaffold",
      "Ana Reyes confirmed the fire watch on P-1",
      "Olga approved P-1",
    ]);
    expect(at(items, 0).querySelectorAll("p")[1]?.textContent).toMatch(/^(Today|\d+ \w+( \d{4})?) \d\d:\d\d$/);
    expect(card.textContent).not.toContain("P-0");
    // Avatars: the actor's initials, a palette colour fixed per actor.
    const avatar = (li: HTMLElement) => li.querySelector<HTMLElement>("[data-avatar]");
    expect(avatar(at(items, 0))?.textContent).toBe("AR");
    expect(avatar(at(items, 2))?.textContent).toBe("O");
    expect(AVATAR_PALETTE).toContain(avatar(at(items, 0))?.dataset.avatar);
    expect(avatar(at(items, 0))?.dataset.avatar).toBe(avatar(at(items, 4))?.dataset.avatar);
    // Bounded: read from shortly before the head, never the whole log.
    const from = seen.filter(isEvents).map((r) => Number(new URL(r.url, "http://x").searchParams.get("from")));
    expect(from[0]).toBe(0);
  });

  it("activity_describes_isolation_events", async () => {
    const iso = (seq: number, event: Record<string, unknown>) =>
      row(seq, { by: OLGA, now: "x", outcome: ok, rechecks: [], signature: null, ...event });
    const events = [
      iso(1, { kind: "system_defined", system: { id: "lv", name: "LV board 2", kind: "electrical", serves: [], points: [] } }),
      iso(2, { kind: "isolation_planned", certificate: "C1", systems: ["lv"] }),
      iso(3, { kind: "point_locked", certificate: "C1", system: "lv", point: "cb-4" }),
      iso(4, { kind: "isolation_verified", certificate: "C1" }),
      iso(5, { kind: "isolation_joined", by: ANA, certificate: "C1", permit: "P-1" }),
      iso(6, { kind: "isolation_lost", by: ANA, certificate: "C1", reason: "Lock missing" }),
      iso(7, { kind: "isolation_removed", certificate: "C1", outcome: refused }),
    ];
    mockFetch(...routes(7, events));
    renderApp("/sites/s1");
    const card = await screen.findByRole("region", { name: copy.overview.today });
    const items = await within(card).findAllByRole("listitem");
    expect(items.map((li) => li.querySelector("p")?.textContent)).toEqual([
      "Olga tried to remove isolation C1 — refused",
      "Ana Reyes reported lost isolation C1",
      "Ana Reyes joined P-1 to isolation C1",
      "Olga verified isolation C1",
      "Olga locked point cb-4 of isolation C1",
      "Olga planned isolation C1",
    ]);
  });

  it("activity_reads_only_the_last_events", async () => {
    const { seen } = mockFetch(...routes(500, []));
    renderApp("/sites/s1");
    const card = await screen.findByRole("region", { name: copy.overview.today });
    expect(await within(card).findByText("No recent changes.")).toBeInTheDocument();
    const from = seen.filter(isEvents).map((r) => Number(new URL(r.url, "http://x").searchParams.get("from")));
    expect(from[0]).toBe(450);
  });

  it("activity_unknown_actor_and_kind", async () => {
    const events = [
      row(1, { kind: "permit_created", by: STRANGER, permit: "P-1", permit_type: "x", holder: STRANGER, volume: box, window: { start: "x", end: null }, now: "x", outcome: ok }),
      row(2, { kind: "something_new", by: STRANGER, detail: STRANGER }),
      row(3, { kind: "role_granted", by: ANA, actor: STRANGER, role: "site-admin", now: "x", outcome: ok }),
    ];
    mockFetch(...routes(3, events));
    renderApp("/sites/s1");
    const card = await screen.findByRole("region", { name: copy.overview.today });
    const items = await within(card).findAllByRole("listitem");
    expect(items).toHaveLength(3);
    const said = items.map((li) => li.querySelector("p")?.textContent);
    expect(said).toEqual([
      "Ana Reyes gave someone the site admin role",
      copy.activity.other,
      "Someone created P-1",
    ]);
    expect(card.innerHTML).not.toContain(STRANGER);
    expect(card.innerHTML).not.toContain("something_new");
    expect(card.innerHTML).not.toContain("something new");
  });

  it("activity_refused_requested_and_ticked", async () => {
    const events = [
      row(1, { kind: "permit_created", by: ANA, permit: "E-1", permit_type: "x", holder: ANA, volume: box, window: { start: "x", end: null }, now: "x", outcome: ok }),
      row(2, { kind: "permit_transitioned", by: ANA, permit: "E-1", transition: { name: "request" }, now: "x", outcome: ok, decision: null, rechecks: [], signature: null }),
      row(3, { kind: "permit_transitioned", by: OLGA, permit: "E-1", transition: { name: "approve" }, now: "x", outcome: refused, decision: null, rechecks: [], signature: null }),
      // A tick that changed a permit (the server records its outcome as "ok").
      row(4, { kind: "ticked", now: "x", changed: ["E-1"], outcome: ok, rechecks: [] }),
      row(5, { kind: "permit_transitioned", by: OLGA, permit: "E-1", transition: { name: "close" }, now: "x", outcome: ok, decision: null, rechecks: [], signature: null }),
      row(6, { kind: "permit_transitioned", by: OLGA, permit: "E-1", transition: { name: "teleport" }, now: "x", outcome: ok, decision: null, rechecks: [], signature: null }),
    ];
    mockFetch(...routes(6, events));
    renderApp("/sites/s1");
    const card = await screen.findByRole("region", { name: copy.overview.today });
    const items = await within(card).findAllByRole("listitem");
    expect(items.map((li) => li.querySelector("p")?.textContent)).toEqual([
      "Olga changed E-1",
      "Olga closed E-1",
      "The site clock updated E-1",
      "Olga tried to approve E-1 — refused",
      "Ana Reyes requested E-1",
      "Ana Reyes created E-1",
    ]);
    expect(card.textContent).not.toContain("teleport");
  });

  it("activity_names_areas_by_label_closed_and_reopened", async () => {
    const events = [
      row(1, { kind: "area_closed", by: OLGA, area: "A-1", label: "Scaffold", volume: box, window: { start: "x", end: null }, now: "x", outcome: ok, rechecks: [] }),
      row(2, { kind: "area_reopened", by: OLGA, area: "A-1", now: "x", outcome: ok, rechecks: [] }),
      // An area the list no longer has: its id stands in.
      row(3, { kind: "area_reopened", by: ANA, area: "A-9", now: "x", outcome: ok, rechecks: [] }),
    ];
    mockFetch(
      on("GET", "/api/sites/s1/areas", () =>
        json(200, [{ area: "A-1", label: "Scaffold", volume: box, window: { start: "2026-11-23T08:00:00Z", end: null } }]),
      ),
      ...routes(3, events),
    );
    renderApp("/sites/s1");
    const card = await screen.findByRole("region", { name: copy.overview.today });
    const items = await within(card).findAllByRole("listitem");
    expect(items.map((li) => li.querySelector("p")?.textContent)).toEqual([
      "Ana Reyes reopened area A-9",
      "Olga reopened area Scaffold",
      "Olga closed area Scaffold",
    ]);
  });

  it("activity_refused_role_changes", async () => {
    const events = [
      row(1, { kind: "role_granted", by: OLGA, actor: ANA, role: "site-admin", now: "x", outcome: refused }),
      row(2, { kind: "role_revoked", by: OLGA, actor: ANA, role: "site-admin", now: "x", outcome: refused }),
      row(3, { kind: "role_revoked", by: ANA, actor: OLGA, role: "site-admin", now: "x", outcome: ok }),
    ];
    mockFetch(...routes(3, events));
    renderApp("/sites/s1");
    const card = await screen.findByRole("region", { name: copy.overview.today });
    const items = await within(card).findAllByRole("listitem");
    expect(items.map((li) => li.querySelector("p")?.textContent)).toEqual([
      "Ana Reyes took the site admin role from Olga",
      "Olga tried to remove the site admin role from Ana Reyes — refused",
      "Olga tried to give Ana Reyes the site admin role — refused",
    ]);
  });

  it("activity_failure_offers_retry", async () => {
    let fail = true;
    mockFetch(
      (req) => (fail && isEvents(req) ? json(500, { error: "internal", message: "boom" }) : undefined),
      ...routes(2, [row(1, { kind: "ticked", now: "x", changed: ["P-1"], outcome: ok, rechecks: [] })]),
    );
    renderApp("/sites/s1");
    const card = await screen.findByRole("region", { name: copy.overview.today });
    const alert = await within(card).findByRole("alert");
    fail = false;
    within(alert).getByRole("button", { name: copy.errors.retry }).click();
    expect(await within(card).findByText("The site clock updated P-1")).toBeInTheDocument();
  });
});
