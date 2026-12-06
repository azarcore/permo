// Shared fake-server data for the override and area tests.

import { json, on, type Route } from "../test/harness";

export const TICKET = "ticket-1";
export const PASSWORD = "test-only password";
export const OVERRIDE_HASH = "e".repeat(64);

export const box = (x0: number, y0: number, z0: number, x1: number, y1: number, z1: number) => ({
  type: "box",
  min: { x: x0, y: y0, z: z0 },
  max: { x: x1, y: y1, z: z1 },
});

export const PLANT_SHAPE = box(0, 0, 4, 10, 10, 8);

export const model = {
  site: "s1",
  name: "Demo building",
  seq: 3,
  spaces: [
    { id: "L2", name: "Level 2", parent: null, level: true, tags: [], shape: box(0, 0, 4, 60, 30, 8) },
    { id: "L2-plant", name: "Level 2 plant room", parent: "L2", level: false, tags: [], shape: PLANT_SHAPE },
  ],
};

export const catalog = {
  seq: 3,
  work_types: [{ id: "core/hot-work", name: "Hot work" }],
  permit_types: [
    {
      id: "core/hot-work",
      work_type: "core/hot-work",
      max_duration_hours: 8,
      approvals: { request: ["requester"], approve: ["area-authority"] },
    },
  ],
  controls: [],
  override: { max_minutes: 120, categories: ["fire", "gas-leak"] },
};

export const members = [
  { actor: "u-alice", name: "Alice", roles: ["requester"] },
  { actor: "u-olga", name: "Olga", roles: ["override-authority"] },
  { actor: "u-bob", name: "Bob", roles: ["area-authority"] },
];

export const statements = [
  {
    id: "override-stmt",
    action: "override",
    version: 1,
    text: "I declare an emergency and accept responsibility for this override.",
    hash: OVERRIDE_HASH,
    pack: "core",
  },
];

export function permitView(extra: Record<string, unknown> = {}) {
  return {
    id: "HOT-1",
    permit_type: "core/hot-work",
    work_type: "core/hot-work",
    holder: "u-alice",
    state: "approved_blocked",
    approved: true,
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

/** The common site routes; `roles` are the caller's at s1. */
export function siteRoutes(opts: { roles: string[]; permit?: () => unknown }): Route[] {
  return [
    on("GET", "/api/whoami", () => json(200, { actor: "u-olga", account: "acc-1" })),
    on("GET", "/api/sites", () => json(200, [{ site: "s1", roles_of_caller: opts.roles }])),
    on("GET", "/api/sites/s1", () => json(200, { site: "s1", seq: 3, packs: [], roles_of_caller: opts.roles })),
    on("GET", "/api/sites/s1/model", () => json(200, model)),
    on("GET", "/api/sites/s1/catalog", () => json(200, catalog)),
    on("GET", "/api/sites/s1/members", () => json(200, members)),
    on("GET", "/api/sites/s1/statements", () => json(200, statements)),
    on("GET", "/api/sites/s1/permits", () => json(200, opts.permit === undefined ? [] : [opts.permit()])),
    on("GET", "/api/sites/s1/permits/HOT-1", () =>
      opts.permit === undefined ? json(404, { error: "not_found", message: "no" }) : json(200, opts.permit()),
    ),
    (req) => (req.url.startsWith("/api/sites/s1/events?") ? json(200, []) : undefined),
    (req) => (req.url.startsWith("/api/sites/s1/verdict-map?") ? json(200, []) : undefined),
    on("POST", "/api/auth/signing-ticket", () => json(201, { ticket: TICKET, expires_at: "2026-11-23T10:02:00Z" })),
  ];
}

export function recorded(event: Record<string, unknown>) {
  return { seq: 40, event: { now: "2026-11-23T10:00:00Z", by: "u-olga", ...event } };
}

/** A site stream the test pushes frames into. */
export function pushableStream() {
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

export function frame(seq: number, kind: string) {
  return `id: ${seq}\nevent: ${kind}\ndata: ${JSON.stringify({ kind })}\n\n`;
}
