import { afterEach, describe, expect, it, vi } from "vitest";

import { json, mockFetch } from "../test/harness";
import { api, ApiError, configureApi, userMessage } from "./client";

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

  it("client_401_calls_on_unauthorized", async () => {
    const onUnauthorized = configure("revoked");
    mockFetch(() => json(401, { error: "unauthorized", message: "missing or invalid API token" }));

    const err = await caught(api.get("/api/sites"));
    expect(err.status).toBe(401);
    expect(onUnauthorized).toHaveBeenCalledTimes(1);

    // The signing flow handles its own 401s.
    await caught(api.post("/api/auth/token", {}, { signing: true }));
    expect(onUnauthorized).toHaveBeenCalledTimes(1);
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
    const err = await caught(api.post("/api/auth/token", {}, { signing: true }));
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
