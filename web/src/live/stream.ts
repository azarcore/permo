// Client for `GET /api/sites/{site}/stream`: server-sent events read with
// `fetch` (EventSource cannot send the bearer header). Resumes only via
// `from` (the server ignores Last-Event-ID). Frames are `id: <seq>`,
// `event: <kind>`, `data: <json>`; comments (`:`) are keep-alives.

import { ApiError, apiPath, noteSeq } from "../api/client";
import { copy } from "../copy";

export interface StreamEvent {
  seq: number;
  kind: string;
  data: unknown;
}

export type ControlKind = "resync" | "unavailable" | "revoked";

export interface StreamControl {
  kind: ControlKind;
  data: unknown;
}

export interface SiteStreamOptions {
  site: string;
  token: string;
  /** Replay the events after this seq first; without it the stream starts live. */
  from?: number;
  onEvent(e: StreamEvent): void;
  /** The server closes the stream right after a control frame. */
  onControl(c: StreamControl): void;
  /** Any frame: an event, a control frame or a keep-alive comment. */
  onFrame(): void;
  /** The server accepted the stream (before any frame). */
  onOpen?(): void;
  signal: AbortSignal;
}

const CONTROL_KINDS: readonly string[] = ["resync", "unavailable", "revoked"];

interface RawFrame {
  id: string | null;
  event: string;
  data: string;
}

/** Splits the text stream into SSE frames; tolerates any chunk split. */
class SseParser {
  private buffer = "";
  private id: string | null = null;
  private event = "";
  private data: string[] = [];

  constructor(
    private readonly onFrame: (frame: RawFrame) => void,
    private readonly onComment: () => void,
  ) {}

  push(text: string): void {
    this.buffer += text;
    for (;;) {
      const end = /\r\n|\r|\n/.exec(this.buffer);
      if (end === null) return;
      // A CR at the very end may be the first half of a CRLF.
      if (end[0] === "\r" && end.index === this.buffer.length - 1) return;
      const line = this.buffer.slice(0, end.index);
      this.buffer = this.buffer.slice(end.index + end[0].length);
      this.line(line);
    }
  }

  private line(line: string): void {
    if (line === "") {
      this.dispatch();
      return;
    }
    if (line.startsWith(":")) {
      this.onComment();
      return;
    }
    const colon = line.indexOf(":");
    const field = colon === -1 ? line : line.slice(0, colon);
    let value = colon === -1 ? "" : line.slice(colon + 1);
    if (value.startsWith(" ")) value = value.slice(1);
    if (field === "data") this.data.push(value);
    else if (field === "event") this.event = value;
    else if (field === "id") this.id = value;
    // `retry` and unknown fields are ignored.
  }

  private dispatch(): void {
    const frame: RawFrame = { id: this.id, event: this.event, data: this.data.join("\n") };
    const hasData = this.data.length > 0;
    this.id = null;
    this.event = "";
    this.data = [];
    if (hasData) this.onFrame(frame);
  }
}

async function httpError(res: Response): Promise<ApiError> {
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
    // Not JSON: keep the generic message.
  }
  return new ApiError(res.status, message, code);
}

function parseData(frame: RawFrame): unknown {
  try {
    return JSON.parse(frame.data) as unknown;
  } catch {
    throw new Error(`stream frame "${frame.event}" has invalid JSON data`);
  }
}

/**
 * Reads one connection of the site stream. Resolves when the server ends
 * the stream or `signal` aborts (no callback runs after the abort); rejects
 * with an `ApiError` when the server refuses the stream (status 0: network),
 * or with an `Error` on a dropped connection or a malformed frame.
 */
export async function openSiteStream(opts: SiteStreamOptions): Promise<void> {
  const { signal } = opts;
  const query = opts.from === undefined ? "" : `?from=${opts.from}`;
  let res: Response;
  try {
    res = await fetch(apiPath`/api/sites/${opts.site}/stream` + query, {
      headers: { Accept: "text/event-stream", Authorization: `Bearer ${opts.token}` },
      signal,
      cache: "no-store",
      credentials: "same-origin",
    });
  } catch {
    if (signal.aborted) return;
    throw new ApiError(0, copy.errors.network, "network");
  }
  if (signal.aborted) {
    await res.body?.cancel().catch(() => undefined);
    return;
  }
  if (!res.ok) throw await httpError(res);
  if (res.body === null) throw new Error("stream response has no body");

  const reader = res.body.getReader();
  const cancel = () => {
    reader.cancel().catch(() => undefined);
  };
  signal.addEventListener("abort", cancel, { once: true });
  const parser = new SseParser(
    (frame) => {
      if (signal.aborted) return;
      const data = parseData(frame);
      opts.onFrame();
      if (CONTROL_KINDS.includes(frame.event)) {
        opts.onControl({ kind: frame.event as ControlKind, data });
        return;
      }
      const seq = frame.id === null ? NaN : Number(frame.id);
      if (frame.id === null || frame.id === "" || !Number.isSafeInteger(seq) || seq < 0) {
        throw new Error(`stream event "${frame.event}" has no valid id`);
      }
      noteSeq(opts.site, seq);
      opts.onEvent({ seq, kind: frame.event, data });
    },
    () => {
      if (!signal.aborted) opts.onFrame();
    },
  );

  opts.onOpen?.();
  const decoder = new TextDecoder();
  try {
    for (;;) {
      const { done, value } = await reader.read();
      if (done || signal.aborted) break;
      parser.push(decoder.decode(value, { stream: true }));
    }
    // An unfinished last frame is dropped, as in EventSource.
  } catch (e) {
    if (signal.aborted) return;
    throw e;
  } finally {
    signal.removeEventListener("abort", cancel);
    cancel();
  }
}
