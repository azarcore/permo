import { afterEach, describe, expect, it, vi } from "vitest";

import { json, mockFetch } from "../test/harness";
import { api, ApiError, configureApi, noteSeq, resetSeqs, userMessage } from "./client";
import { openSiteStream } from "../live/stream";

function configure(token: string | null, onUnauthorized = vi.fn()) {
  configureApi({ getToken: () => token, onUnauthorized });
  return onUnauthorized;
}

async function caught(p: Promise<unknown>): Promise<ApiError> {
  try {
    await p;
  } catch (e) {
    if (e instanceof ApiError) return e;
    throw e;
  }
  throw new Error("expected an ApiError");
}

describe("api client", () => {
  afterEach(() => configure(null));

  it("client_attaches_bearer_and_parses_errors", async () => {
    configure("tok-1");
    const { seen } = mockFetch(
      (req) => (req.url === "/api/whoami" ? json(200, { actor: "a1", account: "acc1" }) : undefined),
      (req) =>
        req.url === "/api/sites/s1"
          ? json(403, { error: "forbidden", message: "forbidden" })
          : undefined,
    );

    await expect(api.get("/api/whoami")).resolves.toEqual({ actor: "a1", account: "acc1" });
    expect(seen[0]?.headers.get("Authorization")).toBe("Bearer tok-1");

    const err = await caught(api.get("/api/sites/s1"));
    expect(err.status).toBe(403);
    expect(err.code).toBe("forbidden");
    expect(err.message).toBe("forbidden");
    expect(seen[1]?.headers.get("Authorization")).toBe("Bearer tok-1");
  });

  it("client_sends_json_body_and_no_bearer_without_token", async () => {
    configure(null);
    const { seen } = mockFetch(() => json(201, { seq: 3 }));
    await expect(api.post("/api/x", { a: 1 })).resolves.toEqual({ seq: 3 });
    expect(seen[0]?.headers.get("Authorization")).toBeNull();
    expect(seen[0]?.headers.get("Content-Type")).toBe("application/json");
    expect(seen[0]?.body).toEqual({ a: 1 });
  });

  it("unauthorized_code_always_signs_out", async () => {
    const onUnauthorized = configure("revoked");
    mockFetch(() => json(401, { error: "unauthorized", message: "missing or invalid API token" }));

    const err = await caught(api.get("/api/sites"));
    expect(err.status).toBe(401);
    expect(err.code).toBe("unauthorized");
    // Reported with the token the refused request carried.
    expect(onUnauthorized).toHaveBeenLastCalledWith("revoked");

    // Also on the auth endpoints: a dead token is dead wherever it shows up.
    await caught(api.post("/api/auth/sign-out", undefined));
    await caught(api.post("/api/auth/signing-ticket", { password: "pw" }));
    expect(onUnauthorized).toHaveBeenCalledTimes(3);
  });

  it("reauthentication_required_does_not_sign_out", async () => {
    const onUnauthorized = configure("tok");
    mockFetch(
      (req) =>
        req.url === "/api/auth/token"
          ? json(401, { error: "invalid_credentials", message: "invalid username or password" })
          : undefined,
      (req) =>
        req.url === "/api/auth/signing-ticket"
          ? json(401, { error: "invalid_credentials", message: "invalid username or password" })
          : undefined,
      () =>
        json(401, {
          error: "reauthentication_required",
          message: "a valid signing ticket is required; re-authenticate and retry",
        }),
    );

    const signIn = await caught(api.post("/api/auth/token", {}));
    expect(signIn.code).toBe("invalid_credentials");
    const ticket = await caught(api.post("/api/auth/signing-ticket", { password: "wrong" }));
    expect(ticket.code).toBe("invalid_credentials");
    const signed = await caught(api.post("/api/sites/s1/permits/p1/transitions", {}));
    expect(signed.status).toBe(401);
    expect(signed.code).toBe("reauthentication_required");
    expect(onUnauthorized).not.toHaveBeenCalled();
  });

  it("unauthorized_without_code_signs_out", async () => {
    const onUnauthorized = configure("tok");
    mockFetch(() => new Response("proxy says no", { status: 401 }));
    await caught(api.get("/api/sites"));
    expect(onUnauthorized).toHaveBeenCalledWith("tok");
  });

  it("client_429_exposes_retry_after", async () => {
    configure(null);
    mockFetch(() =>
      json(
        429,
        { error: "too_many_attempts", message: "too many failed attempts; retry later" },
        { "Retry-After": "120" },
      ),
    );
    const err = await caught(api.post("/api/auth/token", {}));
    expect(err.status).toBe(429);
    expect(err.code).toBe("too_many_attempts");
    expect(err.retryAfter).toBe(120);
  });

  it("client_network_failure_is_an_api_error", async () => {
    configure(null);
    vi.stubGlobal("fetch", vi.fn(() => Promise.reject(new TypeError("Failed to fetch"))));
    const err = await caught(api.get("/api/sites"));
    expect(err.status).toBe(0);
    expect(err.code).toBe("network");
  });

  it("client_204_resolves_undefined", async () => {
    configure("t");
    mockFetch(() => json(204, null));
    await expect(api.post("/api/auth/sign-out", undefined)).resolves.toBeUndefined();
  });
});

describe("userMessage", () => {
  it("user_message_uses_plain_copy_for_common_failures", () => {
    expect(userMessage(new ApiError(0, "x", "network"))).toMatch(/Can't reach/);
    expect(userMessage(new ApiError(404, "not found", "not_found"))).toMatch(/not a member/);
    expect(userMessage(new ApiError(422, "label is too long", "invalid_input"))).toBe(
      "label is too long",
    );
  });
});

describe("Permo-Min-Seq", () => {
  afterEach(() => {
    resetSeqs();
    configure(null);
    vi.unstubAllGlobals();
  });

  it("no_header_before_any_seq", async () => {
    configure("t");
    const { seen } = mockFetch(() => json(200, {}));
    await api.get("/api/sites/s1/permits");
    expect(seen[0]?.headers.get("Permo-Min-Seq")).toBeNull();
  });

  it("sends_min_seq_after_a_write", async () => {
    configure("t");
    const { seen } = mockFetch(
      (req) => (req.method === "POST" ? json(201, { seq: 41, event: {} }) : json(200, {})),
    );
    await api.post("/api/sites/s1/permits", { a: 1 });
    await api.get("/api/sites/s1/permits");
    expect(seen[0]?.headers.get("Permo-Min-Seq")).toBeNull();
    expect(seen[1]?.headers.get("Permo-Min-Seq")).toBe("41");
    // Only the highest is kept; a late lower answer never lowers it.
    noteSeq("s1", 10);
    await api.get("/api/sites/s1/permits");
    expect(seen[2]?.headers.get("Permo-Min-Seq")).toBe("41");
  });

  it("min_seq_tracks_stream_ids", async () => {
    configure("t");
    const enc = new TextEncoder();
    const body = new ReadableStream<Uint8Array>({
      start(c) {
        c.enqueue(enc.encode('id: 57\nevent: ticked\ndata: {"kind":"ticked"}\n\n'));
        c.close();
      },
    });
    vi.stubGlobal("fetch", vi.fn(async () => new Response(body, { status: 200 })));
    await openSiteStream({
      site: "s1",
      token: "t",
      signal: new AbortController().signal,
      onEvent: () => undefined,
      onControl: () => undefined,
      onFrame: () => undefined,
    });
    vi.unstubAllGlobals();
    const { seen } = mockFetch(() => json(200, {}));
    await api.get("/api/sites/s1");
    expect(seen[0]?.headers.get("Permo-Min-Seq")).toBe("57");
  });

  it("min_seq_is_per_site", async () => {
    configure("t");
    noteSeq("s1", 5);
    noteSeq("s2", 9);
    const { seen } = mockFetch(() => json(200, {}));
    await api.get("/api/sites/s1/areas");
    await api.get("/api/sites/s2/areas");
    await api.get("/api/sites/s3/areas");
    await api.get("/api/sites");
    await api.get("/api/whoami");
    expect(seen.map((r) => r.headers.get("Permo-Min-Seq"))).toEqual(["5", "9", null, null, null]);
  });

  it("never_sends_on_posts_and_forgets_on_reset", async () => {
    configure("t");
    noteSeq("s1", 5);
    const { seen } = mockFetch(() => json(200, {}));
    await api.post("/api/sites/s1/permits", {});
    expect(seen[0]?.headers.get("Permo-Min-Seq")).toBeNull();
    resetSeqs();
    await api.get("/api/sites/s1");
    expect(seen[1]?.headers.get("Permo-Min-Seq")).toBeNull();
  });

  it("stale_seq_is_forgotten_and_read_retried_once", async () => {
    configure("t");
    noteSeq("s1", 999);
    const { seen } = mockFetch((req) =>
      req.headers.get("Permo-Min-Seq") !== null
        ? json(422, { error: "beyond_head", message: "beyond" })
        : json(200, { ok: true }),
    );
    await expect(api.get("/api/sites/s1")).resolves.toEqual({ ok: true });
    expect(seen).toHaveLength(2);
    expect(seen[0]?.headers.get("Permo-Min-Seq")).toBe("999");
    expect(seen[1]?.headers.get("Permo-Min-Seq")).toBeNull();
    await api.get("/api/sites/s1");
    expect(seen[2]?.headers.get("Permo-Min-Seq")).toBeNull();
  });

  it("a_second_422_surfaces_without_looping", async () => {
    configure("t");
    noteSeq("s1", 999);
    const { seen } = mockFetch(() => json(422, { error: "beyond_head", message: "bad" }));
    const err = await caught(api.get("/api/sites/s1"));
    expect(err.status).toBe(422);
    expect(seen).toHaveLength(2);
  });

  it("other_422_codes_are_not_retried", async () => {
    configure("t");
    noteSeq("s1", 999);
    const { seen } = mockFetch(() => json(422, { error: "invalid_input", message: "bad" }));
    const err = await caught(api.get("/api/sites/s1"));
    expect(err.status).toBe(422);
    expect(seen).toHaveLength(1);
  });

  it("created_sites_seq_is_noted", async () => {
    configure("t");
    const { seen } = mockFetch((req) =>
      req.method === "POST" ? json(201, { seq: 1 }) : json(200, {}),
    );
    await api.post("/api/sites", { site: "new site" });
    await api.get("/api/sites/new%20site");
    expect(seen[1]?.headers.get("Permo-Min-Seq")).toBe("1");
  });
});
