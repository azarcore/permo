#!/usr/bin/env node
// Records the static demo's sample data (web/public/demo/recordings.json)
// from a throwaway server: a fresh, uniquely named database on the test
// PostgreSQL, the demo seed (scripts/demo-seed.mjs), `permo serve` on a free
// port; then, for each demo person, every GET the web app makes on its
// screens, and a Check here answer for every space and work type. The server
// is stopped and the database dropped at the end, whatever happens.
//
//   node scripts/record-demo.mjs [--pg <postgres superuser url>] [--out <file>]
//
// Default PostgreSQL: $E2E_PG or postgres://postgres:permo@localhost:55432
// (scripts/test-db.sh). Needs cargo (builds permo-cli) and psql (or the
// scripts/test-db.sh container). Node standard library only.
//
// The file holds what the web app's demo adapter (web/src/demo/adapter.ts)
// serves: per caller (a username, or "*" for answers the same for everyone),
// "GET <path>" (query left out), "GET <verdict-map path>?workType=<id>" and
// "POST /api/sites/<site>/checks <space> <workType>". Only successful answers
// are recorded; no token or password is ever written.

import { spawn, spawnSync } from "node:child_process";
import { randomBytes } from "node:crypto";
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { createServer } from "node:net";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

import { DEMO_PASSWORD, PEOPLE, PermoApi, SITE, rfc3339 } from "./demo-seed.mjs";

const ROOT = join(dirname(fileURLToPath(import.meta.url)), "..");

/** Ports the local demo and preview servers use: never taken here. */
const RESERVED_PORTS = new Set([8080, 8090, 8096, 8097, 8098, 8480, 8481]);

/** The most events one `GET /events` page returns (the server's cap). */
const EVENTS_PAGE = 500;

function arg(argv, name, fallback) {
  const i = argv.indexOf(name);
  if (i === -1) return fallback;
  if (i + 1 >= argv.length) throw new Error(`missing value for ${name}`);
  return argv[i + 1];
}

/** Runs psql (scripts/psql.sh picks the binary or the test container). */
function psql(url, sql) {
  const r = spawnSync("bash", ["-c", '. scripts/psql.sh; psql "$1" -v ON_ERROR_STOP=1 -qc "$2"', "psql", url, sql], {
    cwd: ROOT,
    encoding: "utf8",
  });
  if (r.status !== 0) throw new Error(`psql failed: ${(r.stderr ?? "").trim()}`);
}

function freePort() {
  return new Promise((resolvePort, reject) => {
    const s = createServer();
    s.on("error", reject);
    s.listen(0, "127.0.0.1", () => {
      const { port } = s.address();
      s.close(() => resolvePort(port));
    });
  });
}

async function unreservedPort() {
  for (;;) {
    const port = await freePort();
    if (!RESERVED_PORTS.has(port)) return port;
  }
}

function seed(phase, args) {
  const r = spawnSync(process.execPath, [join(ROOT, "scripts/demo-seed.mjs"), phase, ...args], {
    cwd: ROOT,
    encoding: "utf8",
  });
  // The seed's output names people and steps, never the password.
  if (r.status !== 0) throw new Error(`demo seed (${phase}) failed: ${(r.stderr ?? "").trim()}`);
}

async function waitHealthy(base, server) {
  for (let i = 0; i < 150; i++) {
    if (server.exitCode !== null) throw new Error("the server did not start");
    try {
      const res = await fetch(`${base}/api/health`);
      if (res.ok) return;
    } catch {
      // not listening yet
    }
    await new Promise((r) => setTimeout(r, 200));
  }
  throw new Error(`the server at ${base} did not become healthy in time`);
}

/**
 * `GET`, or undefined when the server refuses this person (403) or has no such
 * thing for them (404): not recorded, and logged so a gap in the recordings is
 * never silent. Any other failure stops the recording.
 */
async function tryGet(api, path, who) {
  try {
    return await api.get(path);
  } catch (e) {
    if (e.status === 403 || e.status === 404) {
      console.log(`  ${who}: skipped ${path} (${e.status})`);
      return undefined;
    }
    throw e;
  }
}

const enc = encodeURIComponent;

/** Every GET the web app makes for one signed-in person, keyed as the adapter looks them up. */
async function recordPerson(api, now, who) {
  const out = {};
  const keep = async (path, key = `GET ${path.split("?")[0]}`) => {
    const value = await tryGet(api, path, who);
    if (value !== undefined) out[key] = value;
    return value;
  };

  await keep("/api/whoami");
  const sites = (await keep("/api/sites")) ?? [];
  for (const { site } of sites) {
    const base = `/api/sites/${enc(site)}`;
    await keep(base);
    await keep(`${base}/model`);
    const catalog = await keep(`${base}/catalog`);
    await keep(`${base}/areas`);
    const permits = (await keep(`${base}/permits`)) ?? [];
    for (const p of permits) await keep(`${base}/permits/${enc(p.id)}`);
    for (const path of ["members", "people", "isolations", "gas", "overrides", "statements"]) {
      await keep(`${base}/${path}`);
    }
    // The site's whole log on one page: History and Activity read it from
    // the start, and nothing older exists, so "show older" never appears.
    const events = await keep(`${base}/events?from=0&limit=${EVENTS_PAGE}`);
    if (events !== undefined && events.length >= EVENTS_PAGE) {
      throw new Error(`the site log has ${events.length}+ events: more than one page`);
    }
    // The map's answer for each work type, from now (no end), as the map asks.
    for (const w of catalog?.work_types ?? []) {
      const q = new URLSearchParams({ work_type: w.id, start: rfc3339(now) });
      await keep(`${base}/verdict-map?${q}`, `GET ${base}/verdict-map?workType=${w.id}`);
    }
  }
  return out;
}

/** Check here for every space and work type (recorded as the same for everyone). */
async function recordChecks(api, site) {
  const base = `/api/sites/${enc(site)}`;
  const model = await api.get(`${base}/model`);
  const catalog = await api.get(`${base}/catalog`);
  const out = {};
  for (const space of model.spaces) {
    for (const w of catalog.work_types) {
      const recorded = await api.post(`${base}/checks`, {
        work_type: w.id,
        volume: space.shape,
        window: { start: rfc3339(Date.now()) },
      });
      out[`POST ${base}/checks ${space.id} ${w.id}`] = recorded;
    }
  }
  return out;
}

/**
 * JSON with object keys sorted, so equal answers compare equal; with `loose`,
 * evaluation times (`evaluated_at`, `now`) are left out: answers computed a
 * moment apart for different people are the same answer.
 */
function canonical(v, loose = false) {
  if (Array.isArray(v)) return `[${v.map((x) => canonical(x, loose)).join(",")}]`;
  if (typeof v === "object" && v !== null) {
    return `{${Object.keys(v)
      .filter((k) => !(loose && (k === "evaluated_at" || k === "now")))
      .sort()
      .map((k) => `${JSON.stringify(k)}:${canonical(v[k], loose)}`)
      .join(",")}}`;
  }
  return JSON.stringify(v);
}

/** Moves answers that are the same for every person to "*" (the first person's copy). */
function shareCommon(byPerson) {
  const names = Object.keys(byPerson);
  const shared = {};
  const keys = new Set(names.flatMap((n) => Object.keys(byPerson[n])));
  for (const key of [...keys].sort()) {
    const values = names.map((n) => byPerson[n][key]);
    if (values.some((v) => v === undefined)) continue;
    const first = canonical(values[0], true);
    if (values.every((v) => canonical(v, true) === first)) {
      shared[key] = values[0];
      for (const n of names) delete byPerson[n][key];
    }
  }
  return shared;
}

function sortKeys(table) {
  return Object.fromEntries(Object.keys(table).sort().map((k) => [k, table[k]]));
}

async function main(argv) {
  const pg = arg(argv, "--pg", process.env.E2E_PG ?? "postgres://postgres:permo@localhost:55432").replace(/\/$/, "");
  const outFile = resolve(arg(argv, "--out", join(ROOT, "web/public/demo/recordings.json")));
  // Always a new name: never one of the local demos' databases.
  const dbName = `permo_record_${randomBytes(6).toString("hex")}`;
  const db = `${pg}/${dbName}`;

  console.log("== building the server");
  const build = spawnSync("cargo", ["build", "-q", "-p", "permo-cli"], { cwd: ROOT, stdio: "inherit" });
  if (build.status !== 0) throw new Error("cargo build failed");
  const permo = join(ROOT, "target/debug/permo");

  const tmp = mkdtempSync(join(tmpdir(), "permo-record-"));
  let server = null;
  let created = false;
  const cleanup = async () => {
    if (server !== null && server.exitCode === null) {
      const exited = new Promise((r) => server.once("exit", r));
      server.kill("SIGTERM");
      await exited;
    }
    server = null;
    if (created) psql(`${pg}/postgres`, `DROP DATABASE IF EXISTS "${dbName}" WITH (FORCE)`);
    created = false;
    rmSync(tmp, { recursive: true, force: true });
  };
  for (const signal of ["SIGINT", "SIGTERM"]) {
    process.once(signal, () => {
      void cleanup().finally(() => process.exit(130));
    });
  }
  try {
    console.log(`== database ${dbName}`);
    psql(`${pg}/postgres`, `CREATE DATABASE "${dbName}"`);
    created = true;
    seed("accounts", ["--permo", permo, "--db", db]);

    const port = await unreservedPort();
    const base = `http://127.0.0.1:${port}`;
    const config = join(tmp, "permo.toml");
    // No ticks while recording: the log stays as the seed left it.
    writeFileSync(config, `bind = "127.0.0.1:${port}"\ntick_interval_secs = 3600\n`);
    console.log(`== server on ${base}`);
    server = spawn(permo, ["serve", "--config", config], {
      cwd: ROOT,
      env: { ...process.env, PERMO_DATABASE_URL: db, RUST_LOG: process.env.RUST_LOG ?? "warn" },
      stdio: ["ignore", "ignore", "inherit"],
    });
    await waitHealthy(base, server);
    seed("scenario", ["--permo", permo, "--db", db, "--base", base]);

    console.log("== recording");
    const capturedAt = Date.now();
    const byPerson = {};
    const apis = {};
    for (const name of Object.keys(PEOPLE)) {
      const api = new PermoApi(base);
      await api.signIn(name);
      apis[name] = api;
    }
    try {
      // Every person's reads first, then the checks (each check is a log
      // event: the reads must not see them).
      for (const [name, api] of Object.entries(apis)) {
        byPerson[name] = await recordPerson(api, capturedAt, name);
        console.log(`${name}: ${Object.keys(byPerson[name]).length} answers`);
      }
      const checks = await recordChecks(apis.root, SITE);
      console.log(`checks: ${Object.keys(checks).length} answers`);
      const shared = { ...shareCommon(byPerson), ...checks };
      const responses = { "*": sortKeys(shared) };
      for (const name of Object.keys(byPerson)) responses[name] = sortKeys(byPerson[name]);

      // Each person's roles at the demo site, as the server lists them.
      const people = Object.keys(PEOPLE).map((name) => {
        const sites = byPerson[name]["GET /api/sites"] ?? shared["GET /api/sites"] ?? [];
        return { name, roles: sites.find((s) => s.site === SITE)?.roles_of_caller ?? [] };
      });
      const recordings = { capturedAt: new Date(capturedAt).toISOString(), site: SITE, people, responses };
      const text = `${JSON.stringify(recordings, null, 1)}\n`;
      // Never a password or a token in the file.
      const secrets = [DEMO_PASSWORD, ...Object.values(apis).map((a) => a.token)];
      if (secrets.some((s) => typeof s === "string" && s !== "" && text.includes(s))) {
        throw new Error("the recordings contain a password or token; not written");
      }
      writeFileSync(outFile, text);
      console.log(`== wrote ${outFile} (${(Buffer.byteLength(text) / 1024).toFixed(0)} kB)`);
    } finally {
      await Promise.all(Object.values(apis).map((a) => a.signOut()));
    }
  } finally {
    await cleanup();
  }
}

main(process.argv.slice(2)).catch((e) => {
  console.error(`record-demo: ${e.message}`);
  process.exit(1);
});
