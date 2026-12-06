// Typed fetch wrapper for the Permo API: attaches the bearer token, parses
// the server's JSON errors (`{error, message}`) into ApiError, and reports a
// token 401 (`unauthorized`) to the registered handler. A 401 about a
// password (`invalid_credentials`, `reauthentication_required`) is the
// caller's to handle and never ends the session.

import { copy } from "../copy";
import { demoFetch } from "../demo/adapter";
import { DEMO } from "../demo/mode";
import type { components } from "./schema";

export class ApiError extends Error {
  readonly status: number;
  readonly code?: string;
  /** Seconds, from the `Retry-After` header (429 / 503). */
  readonly retryAfter?: number;

  constructor(status: number, message: string, code?: string, retryAfter?: number) {
    super(message);
    this.name = "ApiError";
    this.status = status;
    this.code = code;
    this.retryAfter = retryAfter;
  }
}

export interface RequestOptions {
  signal?: AbortSignal;
}

interface ClientConfig {
  getToken: () => string | null;
  /** `tokenUsed`: the bearer the refused request carried (null: none). */
  onUnauthorized: (tokenUsed: string | null) => void;
}

/**
 * 401 codes about a password the user just typed (sign-in, signing ticket,
 * signed command): the token is still good, so the session stays. Every
 * other 401 (`unauthorized`: missing, invalid or revoked token) ends it.
 */
const PASSWORD_401_CODES: ReadonlySet<string> = new Set([
  "invalid_credentials",
  "reauthentication_required",
]);

/** True when a 401 means the token no longer works. */
export function isSessionEnding(status: number, code: string | undefined): boolean {
  return status === 401 && !(code !== undefined && PASSWORD_401_CODES.has(code));
}

let config: ClientConfig = {
  getToken: () => null,
  onUnauthorized: () => undefined,
};

/** Called once by the auth provider. */
export function configureApi(next: ClientConfig): void {
  config = next;
}

/** A token 401 seen outside this client (the live stream): ends the session. */
export function reportUnauthorized(tokenUsed: string | null): void {
  config.onUnauthorized(tokenUsed);
}

function parseRetryAfter(value: string | null): number | undefined {
  if (value === null) return undefined;
  const secs = Number(value);
  if (Number.isFinite(secs) && secs >= 0) return secs;
  const date = Date.parse(value);
  return Number.isNaN(date) ? undefined : Math.max(0, (date - Date.now()) / 1000);
}

async function errorFrom(res: Response): Promise<ApiError> {
  let code: string | undefined;
  let message: string = copy.errors.generic;
  try {
    const body: unknown = await res.json();
    if (typeof body === "object" && body !== null) {
      const b = body as Record<string, unknown>;
      if (typeof b.error === "string") code = b.error;
      if (typeof b.message === "string" && b.message !== "") message = b.message;
    }
  } catch {
    // Not JSON (e.g. a proxy error page): keep the generic message.
  }
  return new ApiError(res.status, message, code, parseRetryAfter(res.headers.get("Retry-After")));
}

// Highest event seq seen per site (command answers, GET bodies carrying a
// seq, stream ids). Sent as `Permo-Min-Seq` on a site's GETs so a read that
// lands on another server instance never shows state older than our own write.
const highestSeq = new Map<string, number>();

/** Records a seq seen for `site`; only the highest is kept. */
export function noteSeq(site: string, seq: number): void {
  if (!Number.isSafeInteger(seq) || seq < 0) return;
  const known = highestSeq.get(site);
  if (known === undefined || seq > known) highestSeq.set(site, seq);
}

/** Forgets every seen seq (sign-out: nothing carries to the next session). */
export function resetSeqs(): void {
  highestSeq.clear();
}

const SITE_PATH = /^\/api\/sites\/([^/?#]+)(?:[/?#]|$)/;

/** The decoded site id of a `/api/sites/{site}/...` path (null: not a site route). */
function siteOf(path: string): string | null {
  const m = SITE_PATH.exec(path);
  if (m === null || m[1] === undefined) return null;
  try {
    return decodeURIComponent(m[1]);
  } catch {
    return null;
  }
}

async function demoResponse(method: string, path: string, body: unknown, token: string | null): Promise<Response> {
  const answer = await demoFetch(method, path, body, token);
  return new Response(answer.status === 204 ? null : JSON.stringify(answer.json), {
    status: answer.status,
    headers: { "Content-Type": "application/json" },
  });
}

async function request<T>(
  method: string,
  path: string,
  body: unknown,
  opts: RequestOptions = {},
): Promise<T> {
  const token = config.getToken();
  const site = siteOf(path);

  // One retry at most, and only when a stale Permo-Min-Seq was refused (422 beyond_head).
  for (let attempt = 0; ; attempt++) {
    const headers: Record<string, string> = { Accept: "application/json" };
    if (token !== null) headers.Authorization = `Bearer ${token}`;
    if (body !== undefined) headers["Content-Type"] = "application/json";
    let sentMin = false;
    if (method === "GET" && site !== null) {
      const min = highestSeq.get(site);
      if (min !== undefined) {
        headers["Permo-Min-Seq"] = String(min);
        sentMin = true;
      }
    }

    let res: Response;
    // The demo build answers from recorded sample data, never the network.
    // Outside the try: the bundler keeps all code inside one, and the
    // normal build must drop the demo.
    if (DEMO) res = await demoResponse(method, path, body, token);
    else {
      try {
        res = await fetch(path, {
          method,
          headers,
          body: body === undefined ? undefined : JSON.stringify(body),
          signal: opts.signal,
          credentials: "same-origin",
        });
      } catch (e) {
        if (e instanceof DOMException && e.name === "AbortError") throw e;
        throw new ApiError(0, copy.errors.network, "network");
      }
    }

    if (!res.ok) {
      const err = await errorFrom(res);
      if (
        res.status === 422 &&
        err.code === "beyond_head" &&
        sentMin &&
        site !== null &&
        attempt === 0
      ) {
        // The seq is beyond the log (database restored, site re-created):
        // forget it and read again without the header.
        highestSeq.delete(site);
        continue;
      }
      if (isSessionEnding(res.status, err.code)) config.onUnauthorized(token);
      throw err;
    }
    if (res.status === 204) return undefined as T;
    const answer = (await res.json()) as T;
    const noted =
      site ??
      (method === "POST" && path === "/api/sites" && typeof body === "object" && body !== null
        ? ((body as { site?: unknown }).site as string | undefined) ?? null
        : null);
    if (noted !== null && typeof answer === "object" && answer !== null) {
      const seq = (answer as { seq?: unknown }).seq;
      if (typeof seq === "number") noteSeq(noted, seq);
    }
    return answer;
  }
}

/** Plain words for a failed request, for screens that only report it. */
export function userMessage(e: unknown): string {
  if (!(e instanceof ApiError)) return copy.errors.generic;
  // The demo's own answers (not recorded, read-only) say what they mean.
  if (DEMO && e.code?.startsWith("demo_") === true) return e.message;
  if (e.status === 0) return copy.errors.network;
  if (e.status === 403) return copy.errors.forbidden;
  if (e.status === 404) return copy.errors.notFound;
  if (e.status === 500) return copy.errors.server;
  return e.message;
}

export const api = {
  get: <T>(path: string, opts?: RequestOptions) => request<T>("GET", path, undefined, opts),
  post: <T>(path: string, body: unknown, opts?: RequestOptions) =>
    request<T>("POST", path, body, opts),
  /** A DELETE; with `body`, sent as JSON (a signed DELETE carries its signature). */
  del: <T>(path: string, opts?: RequestOptions, body?: unknown) => request<T>("DELETE", path, body, opts),
};

/** Builds `/api/...` paths with each dynamic segment URL-encoded. */
export function apiPath(strings: TemplateStringsArray, ...values: string[]): string {
  return strings.reduce(
    (out, s, i) => out + s + (i < values.length ? encodeURIComponent(values[i] ?? "") : ""),
    "",
  );
}

// Named aliases for the generated OpenAPI schemas (schema.d.ts).
type Schemas = components["schemas"];
export type TokenResponse = Schemas["TokenResponse"];
export type WhoamiResponse = Schemas["WhoamiResponse"];
export type SiteListItem = Schemas["SiteListItem"];
export type SiteView = Schemas["SiteView"];
export type SigningTicketResponse = Schemas["SigningTicketResponse"];
