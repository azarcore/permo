// A small hand-made recording for the demo tests (the real one is produced
// by the recorder). Captured 30 days before the tests' "now".

import type { Recordings } from "./adapter";

export const DAY_MS = 86_400_000;
export const CAPTURED_AT = "2026-11-06T09:00:00Z";
/** The tests' wall clock: 30 days after capture. */
export const NOW = Date.parse(CAPTURED_AT) + 30 * DAY_MS;

const roomShape = { type: "box", min: [0, 0, 0], max: [4, 3, 3] };

export const recordings: Recordings = {
  capturedAt: CAPTURED_AT,
  site: "demo",
  people: [
    { name: "fiona", roles: ["fire-watch"] },
    { name: "alice", roles: ["site-admin"] },
  ],
  responses: {
    "*": {
      "GET /api/sites/demo/model": {
        site: "demo",
        name: "Demo site",
        seq: 40,
        spaces: [
          { id: "room-1", name: "Room 1", level: false, parent: null, shape: roomShape, tags: [] },
        ],
      },
      "GET /api/sites/demo/permits": [
        { id: "GAS-1", state: "issued", valid_until: "2026-11-06T13:00:00Z" },
      ],
      "GET /api/sites/demo/statements": [
        { id: "approve-stmt", action: "approve", version: 1, text: "I approve this work.", hash: "a".repeat(64), pack: "core" },
      ],
      "GET /api/sites/demo/verdict-map?workType=hot-work": [{ space: "room-1", verdict: "red" }],
      "POST /api/sites/demo/checks room-1 hot-work": {
        seq: 41,
        event: { kind: "check_recorded", now: "2026-11-06T09:00:00Z", decision: { verdict: "red" } },
      },
    },
    fiona: {
      "GET /api/whoami": { actor: "fiona", account: "fiona" },
      "GET /api/sites": [{ site: "demo", roles_of_caller: ["fire-watch"] }],
      "GET /api/sites/demo": { site: "demo", seq: 40, packs: [], roles_of_caller: ["fire-watch"] },
    },
  },
};

export { roomShape };
