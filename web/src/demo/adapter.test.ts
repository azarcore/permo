import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { copy } from "../copy";
import { json, mockFetch, on } from "../test/harness";
import { demoFetch, resetDemoData } from "./adapter";
import { CAPTURED_AT, DAY_MS, NOW, recordings, roomShape } from "./fixture";

const FIONA = "demo:fiona";

function serveRecordings() {
  return mockFetch(on("GET", "/demo/recordings.json", () => json(200, recordings)));
}

describe("demo adapter", () => {
  beforeEach(() => {
    vi.useFakeTimers({ toFake: ["Date"] });
    vi.setSystemTime(NOW);
    resetDemoData();
  });
  afterEach(() => {
    vi.useRealTimers();
  });

  it("answers_a_recorded_get_shifted_to_now", async () => {
    const { seen } = serveRecordings();
    const res = await demoFetch("GET", "/api/sites/demo/permits", undefined, FIONA);
    expect(res.status).toBe(200);
    // Recorded valid for 4 hours after capture: still 4 hours from now.
    expect(res.json).toEqual([
      { id: "GAS-1", state: "issued", valid_until: new Date(NOW + 4 * 3_600_000).toISOString().replace(".000", "") },
    ]);
    // The recordings are loaded once.
    await demoFetch("GET", "/api/sites/demo/model", undefined, FIONA);
    expect(seen.filter((r) => r.url === "/demo/recordings.json")).toHaveLength(1);
  });

  it("prefers_the_callers_own_answer", async () => {
    serveRecordings();
    const res = await demoFetch("GET", "/api/sites/demo", undefined, FIONA);
    expect(res).toEqual({
      status: 200,
      json: { site: "demo", seq: 40, packs: [], roles_of_caller: ["fire-watch"] },
    });
    // alice has no own answer and none for everyone: not recorded.
    const other = await demoFetch("GET", "/api/sites/demo", undefined, "demo:alice");
    expect(other.status).toBe(404);
  });

  it("matches_verdict_maps_by_work_type_ignoring_the_window", async () => {
    serveRecordings();
    const path = "/api/sites/demo/verdict-map?work_type=hot-work&start=2026-12-06T09%3A00%3A00Z";
    const res = await demoFetch("GET", path, undefined, FIONA);
    expect(res).toEqual({ status: 200, json: [{ space: "room-1", verdict: "red" }] });
    const other = await demoFetch("GET", "/api/sites/demo/verdict-map?work_type=cold-work&start=x", undefined, FIONA);
    expect(other.status).toBe(404);
  });

  it("unrecorded_path_is_a_clear_not_recorded_answer", async () => {
    serveRecordings();
    const res = await demoFetch("GET", "/api/sites/demo/permits/NOPE-9", undefined, FIONA);
    expect(res).toEqual({
      status: 404,
      json: { error: "demo_not_recorded", message: copy.demo.notRecorded },
    });
  });

  it("refuses_every_write_but_sign_in_and_checks", async () => {
    serveRecordings();
    const refusal = { status: 409, json: { error: "demo_read_only", message: "This is a demo — nothing is saved" } };
    const writes: [string, string][] = [
      ["POST", "/api/auth/signing-ticket"],
      ["POST", "/api/sites/demo/permits/GAS-1/transitions"],
      ["POST", "/api/sites/demo/permits"],
      ["POST", "/api/sites/demo/gas"],
      ["PUT", "/api/sites/demo/areas/a1"],
      ["DELETE", "/api/sites/demo/overrides/o1"],
      ["POST", "/api/auth/sign-out"],
    ];
    for (const [method, path] of writes) {
      expect(await demoFetch(method, path, { any: 1 }, FIONA)).toEqual(refusal);
    }
  });

  it("answers_check_here_by_space_and_work_type", async () => {
    serveRecordings();
    const body = { work_type: "hot-work", volume: { max: [4, 3, 3], type: "box", min: [0, 0, 0] }, window: { start: "x" } };
    const res = await demoFetch("POST", "/api/sites/demo/checks", body, FIONA);
    expect(res.status).toBe(200);
    expect(res.json).toMatchObject({
      seq: 41,
      event: { kind: "check_recorded", now: new Date(Date.parse(CAPTURED_AT) + 30 * DAY_MS).toISOString().replace(".000", "") },
    });
    const unknown = await demoFetch(
      "POST",
      "/api/sites/demo/checks",
      { work_type: "cold-work", volume: roomShape, window: { start: "x" } },
      FIONA,
    );
    expect(unknown.status).toBe(404);
    expect(unknown.json).toMatchObject({ error: "demo_not_recorded" });
  });

  it("demo_sign_in_rejects_wrong_password", async () => {
    serveRecordings();
    const ok = await demoFetch("POST", "/api/auth/token", { username: "fiona", password: "demo", label: "web browser" }, null);
    expect(ok.status).toBe(201);
    expect(ok.json).toMatchObject({ token: "demo:fiona" });

    for (const attempt of [
      { username: "fiona", password: "wrong" },
      { username: "nobody", password: "demo" },
      { username: "", password: "" },
    ]) {
      const res = await demoFetch("POST", "/api/auth/token", attempt, null);
      expect(res.status).toBe(401);
      expect(res.json).toMatchObject({ error: "invalid_credentials" });
    }
  });

  it("reads_need_a_demo_person", async () => {
    serveRecordings();
    expect((await demoFetch("GET", "/api/sites/demo/permits", undefined, null)).status).toBe(401);
    expect((await demoFetch("GET", "/api/sites/demo/permits", undefined, "demo:nobody")).json).toMatchObject({
      error: "unauthorized",
    });
    // whoami of a listed person needs no recording.
    expect(await demoFetch("GET", "/api/whoami", undefined, "demo:alice")).toEqual({
      status: 200,
      json: { actor: "alice", account: "alice" },
    });
  });

  it("missing_recordings_let_nobody_in", async () => {
    mockFetch();
    const res = await demoFetch("GET", "/api/sites/demo/permits", undefined, FIONA);
    expect(res.status).toBe(401);
    const signIn = await demoFetch("POST", "/api/auth/token", { username: "fiona", password: "demo" }, null);
    expect(signIn.status).toBe(401);
  });
});
