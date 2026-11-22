import { describe, expect, it, vi } from "vitest";

import { ApiError } from "../api/client";
import { openSiteStream, type StreamControl, type StreamEvent } from "./stream";

/** A response body the test writes into, chunk by chunk. */
function sse() {
  let ctrl!: ReadableStreamDefaultController<Uint8Array>;
  const body = new ReadableStream<Uint8Array>({
    start(c) {
      ctrl = c;
    },
  });
  const enc = new TextEncoder();
  return {
    body,
    push: (text: string) => ctrl.enqueue(enc.encode(text)),
    close: () => ctrl.close(),
  };
}

function stubFetch(res: () => Response) {
  const calls: { url: string; init: RequestInit }[] = [];
  vi.stubGlobal(
    "fetch",
    vi.fn(async (input: RequestInfo | URL, init: RequestInit = {}) => {
      calls.push({ url: String(input), init });
      return res();
    }),
  );
  return calls;
}

function collect() {
  const events: StreamEvent[] = [];
  const controls: StreamControl[] = [];
  let frames = 0;
  let opened = 0;
  return {
    events,
    controls,
    frames: () => frames,
    opened: () => opened,
    handlers: {
      onEvent: (e: StreamEvent) => events.push(e),
      onControl: (c: StreamControl) => controls.push(c),
      onFrame: () => {
        frames += 1;
      },
      onOpen: () => {
        opened += 1;
      },
    },
  };
}

describe("site stream client", () => {
  it("parses_split_frames_and_comments", async () => {
    const s = sse();
    stubFetch(() => new Response(s.body, { status: 200 }));
    const got = collect();
    const done = openSiteStream({
      site: "s1",
      token: "tok",
      signal: new AbortController().signal,
      ...got.handlers,
    });

    // An event split across chunks, mid-field and between the two newlines.
    s.push("id: 7\nev");
    s.push('ent: ticked\ndata: {"kind":"ticked",');
    s.push('"changed":[]}\n');
    s.push("\n");
    // A keep-alive comment, CRLF line endings, a CR split from its LF.
    s.push(":\n\n");
    s.push('id: 8\r\nevent: area_closed\r\ndata: {"a":\r');
    s.push("\n");
    // Multi-line data joins with "\n" (JSON allows the newline as whitespace).
    s.push('data: "x"}\r\n\r\n');
    s.push('event: resync\ndata: {"missed":2,"last_seq":8}\n\n');
    s.close();
    await done;

    expect(got.opened()).toBe(1);
    expect(got.events).toEqual([
      { seq: 7, kind: "ticked", data: { kind: "ticked", changed: [] } },
      { seq: 8, kind: "area_closed", data: { a: "x" } },
    ]);
    expect(got.controls).toEqual([{ kind: "resync", data: { missed: 2, last_seq: 8 } }]);
    // Two events, one keep-alive, one control frame.
    expect(got.frames()).toBe(4);
  });

  it("sends_bearer_header_and_from", async () => {
    const s = sse();
    const calls = stubFetch(() => new Response(s.body, { status: 200 }));
    s.close();
    await openSiteStream({
      site: "north plant",
      token: "secret-token",
      from: 42,
      signal: new AbortController().signal,
      ...collect().handlers,
    });
    expect(calls).toHaveLength(1);
    const [call] = calls;
    expect(call?.url).toBe("/api/sites/north%20plant/stream?from=42");
    expect(call?.url).not.toContain("secret-token");
    expect(new Headers(call?.init.headers).get("Authorization")).toBe("Bearer secret-token");
  });

  it("http_error_rejects_with_status_and_code", async () => {
    stubFetch(
      () =>
        new Response(JSON.stringify({ error: "quarantined", message: "site unavailable" }), {
          status: 503,
          headers: { "Content-Type": "application/json" },
        }),
    );
    const got = collect();
    const err = await openSiteStream({
      site: "s1",
      token: "tok",
      signal: new AbortController().signal,
      ...got.handlers,
    }).catch((e: unknown) => e);
    expect(err).toBeInstanceOf(ApiError);
    expect((err as ApiError).status).toBe(503);
    expect((err as ApiError).code).toBe("quarantined");
    expect(got.opened()).toBe(0);
  });

  it("event_without_id_is_a_protocol_error", async () => {
    const s = sse();
    stubFetch(() => new Response(s.body, { status: 200 }));
    const done = openSiteStream({
      site: "s1",
      token: "tok",
      signal: new AbortController().signal,
      ...collect().handlers,
    });
    s.push('event: ticked\ndata: {"kind":"ticked"}\n\n');
    await expect(done).rejects.toThrow(/id/);
  });

  it("abort_ends_quietly_without_more_callbacks", async () => {
    const s = sse();
    stubFetch(() => new Response(s.body, { status: 200 }));
    const abort = new AbortController();
    const got = collect();
    const done = openSiteStream({ site: "s1", token: "tok", signal: abort.signal, ...got.handlers });
    s.push('id: 1\nevent: ticked\ndata: {"kind":"ticked"}\n\n');
    await vi.waitFor(() => expect(got.events).toHaveLength(1));
    abort.abort();
    await expect(done).resolves.toBeUndefined();
    expect(got.events).toHaveLength(1);
  });
});
