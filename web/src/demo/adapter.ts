// The demo's server: answers the API client from recorded sample data
// instead of the network. Reads come from the recordings (shifted to the
// viewer's present); sign-in accepts the listed people with the password
// `demo`; Check here is answered from recordings by space and work type.
// Every other write is refused: the demo never pretends to record anything.

import { copy } from "../copy";
import { shiftTimes } from "./timeShift";

export { DEMO } from "./mode";

export interface DemoPerson {
  name: string;
  roles: string[];
}

/** `web/public/demo/recordings.json`, written by the recorder. */
export interface Recordings {
  /** When the data was recorded (RFC 3339). */
  capturedAt: string;
  site: string;
  people: DemoPerson[];
  /**
   * Per caller (a person's name, or "*" for answers the same for everyone),
   * by `"GET <path without query>"`, `"GET <verdict-map path>?workType=<id>"`
   * or `"POST /api/sites/{site}/checks <space> <workType>"`.
   */
  responses: Record<string, Record<string, unknown>>;
}

export interface DemoAnswer {
  status: number;
  json: unknown;
}

/** The demo's only password. */
export const DEMO_PASSWORD = "demo";
const TOKEN_PREFIX = "demo:";

interface Loaded {
  recordings: Recordings;
  /** now − capture time, fixed when the recordings load. */
  deltaMs: number;
}

let loading: Promise<Loaded | null> | null = null;

function isRecordings(v: unknown): v is Recordings {
  if (typeof v !== "object" || v === null) return false;
  const r = v as Record<string, unknown>;
  return (
    typeof r.capturedAt === "string" &&
    !Number.isNaN(Date.parse(r.capturedAt)) &&
    typeof r.site === "string" &&
    Array.isArray(r.people) &&
    typeof r.responses === "object" &&
    r.responses !== null
  );
}

async function fetchRecordings(): Promise<Loaded | null> {
  try {
    const res = await fetch(`${import.meta.env.BASE_URL}demo/recordings.json`, {
      headers: { Accept: "application/json" },
      credentials: "same-origin",
    });
    if (!res.ok) return null;
    const body: unknown = await res.json();
    if (!isRecordings(body)) return null;
    return { recordings: body, deltaMs: Date.now() - Date.parse(body.capturedAt) };
  } catch {
    return null;
  }
}

/** The recordings, fetched once (a failed fetch is tried again next time). */
async function load(): Promise<Loaded | null> {
  loading ??= fetchRecordings();
  const loaded = await loading;
  if (loaded === null) loading = null;
  return loaded;
}

/** Forgets the loaded recordings (tests). */
export function resetDemoData(): void {
  loading = null;
}

/** The people one can sign in as (empty when the recordings are missing). */
export async function demoPeople(): Promise<DemoPerson[]> {
  return (await load())?.recordings.people ?? [];
}

function answer(status: number, json: unknown): DemoAnswer {
  return { status, json };
}

const readOnly = (): DemoAnswer =>
  answer(409, { error: "demo_read_only", message: copy.demo.readOnly });
const notRecorded = (): DemoAnswer =>
  answer(404, { error: "demo_not_recorded", message: copy.demo.notRecorded });
const unauthorized = (): DemoAnswer =>
  answer(401, { error: "unauthorized", message: "missing or invalid API token" });
const invalidCredentials = (): DemoAnswer =>
  answer(401, { error: "invalid_credentials", message: copy.signIn.invalidCredentials });

function field(body: unknown, name: string): unknown {
  return typeof body === "object" && body !== null ? (body as Record<string, unknown>)[name] : undefined;
}

/** JSON with object keys sorted, so equal shapes compare equal. */
function canonical(v: unknown): string {
  if (Array.isArray(v)) return `[${v.map(canonical).join(",")}]`;
  if (typeof v === "object" && v !== null) {
    const entries = Object.entries(v)
      .filter(([, x]) => x !== undefined)
      .sort(([a], [b]) => (a < b ? -1 : a > b ? 1 : 0));
    return `{${entries.map(([k, x]) => `${JSON.stringify(k)}:${canonical(x)}`).join(",")}}`;
  }
  return JSON.stringify(v) ?? "null";
}

function lookup(rec: Recordings, caller: string, key: string): { found: boolean; value: unknown } {
  for (const who of [caller, "*"]) {
    const table = rec.responses[who];
    if (table !== undefined && Object.hasOwn(table, key)) return { found: true, value: table[key] };
  }
  return { found: false, value: undefined };
}

const CHECKS = /^(\/api\/sites\/[^/]+)\/checks$/;
const VERDICT_MAP = /\/verdict-map$/;

/** The id of the recorded space whose shape is `volume` (Check here sends the shape). */
function spaceOf(rec: Recordings, caller: string, sitePath: string, volume: unknown): string | null {
  const model = lookup(rec, caller, `GET ${sitePath}/model`).value;
  const spaces = field(model, "spaces");
  if (!Array.isArray(spaces) || volume === undefined) return null;
  const wanted = canonical(volume);
  for (const s of spaces) {
    const id = field(s, "id");
    if (typeof id === "string" && canonical(field(s, "shape")) === wanted) return id;
  }
  return null;
}

/**
 * Answers one API request from the recordings. `token` is the demo token
 * (`demo:<name>`) the client holds, or null.
 */
export async function demoFetch(
  method: string,
  path: string,
  body: unknown,
  token: string | null,
): Promise<DemoAnswer> {
  const q = path.indexOf("?");
  const pathname = q === -1 ? path : path.slice(0, q);
  const query = new URLSearchParams(q === -1 ? "" : path.slice(q + 1));
  const loaded = await load();
  const people = loaded?.recordings.people ?? [];
  const known = (name: unknown) => typeof name === "string" && people.some((p) => p.name === name);

  if (method === "POST" && pathname === "/api/auth/token") {
    const username = field(body, "username");
    if (!known(username) || field(body, "password") !== DEMO_PASSWORD) return invalidCredentials();
    return answer(201, { token: `${TOKEN_PREFIX}${String(username)}`, token_id: `demo-${String(username)}` });
  }

  const checks = method === "POST" ? CHECKS.exec(pathname) : null;
  if (method !== "GET" && checks === null) return readOnly();

  const caller = token?.startsWith(TOKEN_PREFIX) === true ? token.slice(TOKEN_PREFIX.length) : null;
  if (loaded === null || caller === null || !known(caller)) return unauthorized();
  const { recordings, deltaMs } = loaded;

  let key: string;
  if (checks !== null) {
    const space = spaceOf(recordings, caller, checks[1] ?? "", field(body, "volume"));
    const workType = field(body, "work_type");
    if (space === null || typeof workType !== "string") return notRecorded();
    key = `POST ${pathname} ${space} ${workType}`;
  } else if (VERDICT_MAP.test(pathname)) {
    // Matched by work type only: the window asked about is "now" in the demo.
    key = `GET ${pathname}?workType=${query.get("work_type") ?? ""}`;
  } else {
    key = `GET ${pathname}`;
  }

  const hit = lookup(recordings, caller, key);
  if (hit.found) return answer(200, shiftTimes(hit.value, deltaMs));
  if (key === "GET /api/whoami") return answer(200, { actor: caller, account: caller });
  return notRecorded();
}
