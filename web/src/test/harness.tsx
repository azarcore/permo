// Test helpers: a fake `fetch` routed by method + path, and the app rendered
// in a memory router.

import { render } from "@testing-library/react";
import type { ReactNode } from "react";
import { MemoryRouter, useLocation } from "react-router";
import { vi } from "vitest";

import { AppProviders, makeQueryClient } from "../app/App";
import { AppRoutes } from "../app/routes";

export interface SeenRequest {
  method: string;
  url: string;
  headers: Headers;
  body: unknown;
}

/** A held answer (a `Promise`) lets a test decide when the response lands. */
export type Route = (req: SeenRequest) => Response | Promise<Response> | undefined;

export function json(status: number, body: unknown, headers: Record<string, string> = {}): Response {
  return new Response(status === 204 ? null : JSON.stringify(body), {
    status,
    headers: { "Content-Type": "application/json", ...headers },
  });
}

/** A site stream the server keeps open without sending anything. */
function silentStream(): Response {
  return new Response(new ReadableStream<Uint8Array>(), {
    status: 200,
    headers: { "Content-Type": "text/event-stream" },
  });
}

/**
 * Stubs global fetch; `routes` are tried in order. An unmatched site stream
 * (`/api/sites/{site}/stream`) stays open and silent; anything else → 404.
 */
export function mockFetch(...routes: Route[]) {
  const seen: SeenRequest[] = [];
  const fn = vi.fn(async (input: RequestInfo | URL, init: RequestInit = {}) => {
    const req: SeenRequest = {
      method: init.method ?? "GET",
      url: String(input),
      headers: new Headers(init.headers),
      body: typeof init.body === "string" ? JSON.parse(init.body) : undefined,
    };
    seen.push(req);
    for (const r of routes) {
      const res = r(req);
      if (res !== undefined) return res;
    }
    if (/^\/api\/sites\/[^/]+\/stream(\?|$)/.test(req.url)) return silentStream();
    return json(404, { error: "not_found", message: "not found" });
  });
  vi.stubGlobal("fetch", fn);
  return { fn, seen };
}

/** Answers `method path` with `res()` (fresh Response each time). */
export function on(method: string, path: string, res: (req: SeenRequest) => Response): Route {
  return (req) => (req.method === method && req.url === path ? res(req) : undefined);
}

/** The router's current path and query, for tests that follow navigation. */
export function LocationProbe() {
  const { pathname, search } = useLocation();
  return <output data-testid="location">{pathname + search}</output>;
}

/**
 * `retries: true` keeps the app's retry policy (2 retries on 5xx/network,
 * with its backoff); by default a failed request is not retried. `extra` is
 * rendered inside the router and providers, after the app.
 */
export function renderApp(
  path: string,
  { retries = false, extra }: { retries?: boolean; extra?: ReactNode } = {},
) {
  const client = makeQueryClient();
  if (!retries) client.setDefaultOptions({ queries: { retry: false } });
  return render(
    <MemoryRouter initialEntries={[path]}>
      <AppProviders client={client}>
        <AppRoutes />
        {extra}
      </AppProviders>
    </MemoryRouter>,
  );
}
