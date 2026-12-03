#!/usr/bin/env node
// Seeds the Permo demo: the demo building, its people and a starting
// scenario (gas-line work active in the level 2 plant room, under a verified
// isolation of the level 2 gas supply). Used by
// scripts/demo.sh and scripts/e2e.sh; the e2e fixtures import the HTTP
// helpers below. Node standard library only.
//
//   node scripts/demo-seed.mjs accounts --permo <bin> --db <url>
//       (no server needed) applies migrations, publishes the facility pack,
//       and creates the people's actors and login accounts unless they exist.
//   node scripts/demo-seed.mjs scenario --permo <bin> --db <url> --base <http://host:port>
//       (server running) creates the demo site, grants roles, defines the
//       systems LV-2 and GAS-L2, locks and verifies isolation ISO-1 on
//       GAS-L2 and walks GAS-1 (gas-line work, level 2 plant room, joined
//       to ISO-1) to Active. Skips what exists.
//
// Every step is idempotent: re-running reuses what is already there.
//
// TEST-ONLY PASSWORD: every demo / e2e account uses DEMO_PASSWORD below. It
// is not a secret and must never be used for a real account or a real site.

import { spawnSync } from "node:child_process";
import { readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

const ROOT = join(dirname(fileURLToPath(import.meta.url)), "..");

/** The one shared TEST-ONLY password of every demo and e2e account. */
export const DEMO_PASSWORD = "permo-demo-test-only";

export const SITE = "demo";
export const PACK_DIR = "packs/facility-maintenance";
export const SITE_FILE = "scenarios/sites/demo-building.toml";
export const VOCABULARY = "packs/_vocabulary/hazards.toml";
export const PACK_ID = "facility-maintenance";

/** The demo people: username, display name, roles at the demo site. */
export const PEOPLE = {
  root: { name: "Site admin", roles: [] }, // site-admin from site creation
  alice: { name: "Alice (requester)", roles: ["requester"] },
  bob: { name: "Bob (area authority)", roles: ["area-authority"] },
  ivan: { name: "Ivan (issuer)", roles: ["issuer"] },
  olga: { name: "Olga (override authority)", roles: ["override-authority"] },
  fiona: { name: "Fiona (fire watch)", roles: ["fire-watch"] },
  gary: { name: "Gary (gas tester)", roles: ["gas-tester"] },
  iris: { name: "Iris (isolation authority)", roles: ["isolation-authority"] },
};

/** The demo's systems, as a define request names them. */
export const SYSTEMS = [
  {
    id: "LV-2",
    name: "LV board 2",
    kind: "electrical",
    serves: ["L2-office", "L2-plant-room", "L3-roof-access"],
    points: [
      { id: "CB-2.4", name: "Breaker 2.4", space: "L2-plant-room", method: "Open breaker 2.4, lock and tag" },
      { id: "CB-2.5", name: "Breaker 2.5", space: "L2-plant-room", method: "Open breaker 2.5, lock and tag" },
    ],
  },
  {
    id: "GAS-L2",
    name: "Gas supply L2",
    kind: "process",
    serves: ["L2-plant-room"],
    points: [{ id: "V-12", name: "Gas valve 12", space: "L2-plant-room", method: "Close valve 12, lock and tag" }],
  },
];

/** The starting scenario's isolation: GAS-L2, locked and verified by iris. */
export const GAS_ISOLATION = "ISO-1";
export const GAS_SYSTEM = "GAS-L2";

/** The starting scenario's permit. */
export const GAS_PERMIT = "GAS-1";

const HOUR = 3_600_000;

/** RFC 3339 with Z and whole seconds, as the server expects. */
export function rfc3339(ms) {
  return new Date(Math.floor(ms / 1000) * 1000).toISOString().replace(/\.\d{3}Z$/, "Z");
}

/** Runs the permo CLI; `input` goes to stdin (passwords never in args). */
function permo(bin, db, args, input) {
  const r = spawnSync(bin, ["--database-url", db, ...args], {
    cwd: ROOT,
    input: input ?? "",
    encoding: "utf8",
  });
  return { ok: r.status === 0, out: (r.stdout ?? "").trim(), err: (r.stderr ?? "").trim() };
}

function must(result, what) {
  if (!result.ok) throw new Error(`${what} failed: ${result.err || result.out}`);
  return result.out;
}

/** The shape of a space of the demo building, from the server's model. */
export async function spaceShape(api, space) {
  const model = await api.get(`/api/sites/${SITE}/model`);
  const found = model.spaces.find((s) => s.id === space);
  if (found === undefined) throw new Error(`no space ${space}`);
  return found.shape;
}

/** A minimal Permo HTTP client for one signed-in person. */
export class PermoApi {
  constructor(base) {
    this.base = base.replace(/\/$/, "");
    this.token = null;
    this.password = null;
  }

  async request(method, path, body) {
    const headers = { Accept: "application/json" };
    if (this.token !== null) headers.Authorization = `Bearer ${this.token}`;
    if (body !== undefined) headers["Content-Type"] = "application/json";
    const res = await fetch(this.base + path, {
      method,
      headers,
      body: body === undefined ? undefined : JSON.stringify(body),
    });
    const text = await res.text();
    const data = text === "" ? undefined : JSON.parse(text);
    if (!res.ok) {
      const err = new Error(`${method} ${path} → ${res.status} ${data?.error ?? ""}`);
      err.status = res.status;
      err.code = data?.error;
      throw err;
    }
    return data;
  }

  get(path) {
    return this.request("GET", path);
  }

  post(path, body) {
    return this.request("POST", path, body);
  }

  del(path) {
    return this.request("DELETE", path);
  }

  /** Signs in; returns the actor id. */
  async signIn(username, password = DEMO_PASSWORD) {
    const t = await this.post("/api/auth/token", { username, password, label: "demo seed" });
    this.token = t.token;
    this.password = password;
    const who = await this.get("/api/whoami");
    this.actor = who.actor;
    return who.actor;
  }

  async signOut() {
    if (this.token === null) return;
    await this.post("/api/auth/sign-out").catch(() => undefined);
    this.token = null;
    this.password = null;
  }

  /** A signing ticket and the hash of the site's current statement for `action`. */
  async signature(site, action) {
    const statements = await this.get(`/api/sites/${site}/statements`);
    const statement = statements.find((s) => s.action === action);
    if (statement === undefined) throw new Error(`no statement for ${action}`);
    const ticket = await this.post("/api/auth/signing-ticket", { password: this.password });
    return { signing_ticket: ticket.ticket, statement_hash: statement.hash };
  }

  /** Records a command; throws when the recorded outcome is an error. */
  static expectOk(recorded, what) {
    const outcome = recorded.event?.outcome;
    if (outcome?.result === "error") throw new Error(`${what} refused: ${outcome.error}`);
    return recorded;
  }

  /**
   * Creates a permit. `systems` ([{ system, need: "isolated" | "live" }])
   * is required for a permit type that needs isolation (gas-line work,
   * electrical work): Request is refused without one system isolated.
   *
   * @param {string} site
   * @param {{ permit: string, permitType: string, holder: string, volume: unknown,
   *   start: number, end: number, systems?: { system: string, need: string }[] }} permit
   */
  async createPermit(site, { permit, permitType, holder, volume, start, end, systems }) {
    const recorded = await this.post(`/api/sites/${site}/permits`, {
      permit,
      permit_type: permitType,
      holder,
      volume,
      window: { start: rfc3339(start), end: rfc3339(end) },
      ...(systems === undefined ? {} : { systems }),
    });
    return PermoApi.expectOk(recorded, `create ${permit}`);
  }

  /** A signed transition; returns the 201 body (outcome not checked). */
  async transition(site, permit, transition) {
    const body = typeof transition === "string" ? { name: transition } : transition;
    const sig = await this.signature(site, body.name);
    return this.post(`/api/sites/${site}/permits/${encodeURIComponent(permit)}/transitions`, {
      transition: body,
      ...sig,
    });
  }

  async transitionOk(site, permit, transition) {
    const name = typeof transition === "string" ? transition : transition.name;
    return PermoApi.expectOk(await this.transition(site, permit, transition), `${name} ${permit}`);
  }

  /**
   * A signed isolation request (`action` as the statements name it, e.g.
   * "lock_point"; the statement shown has a hyphenated id, "lock-point")
   * whose recorded outcome must be ok. `path` is under the site.
   */
  async signedOk(site, action, path, body = {}) {
    const sig = await this.signature(site, action);
    const recorded = await this.post(`/api/sites/${site}${path}`, { ...body, ...sig });
    return PermoApi.expectOk(recorded, `${action} ${path}`);
  }

  /** The site's systems and isolation certificates. */
  isolations(site) {
    return this.get(`/api/sites/${site}/isolations`);
  }

  /**
   * Plans `certificate` over `systems`, locks every point still unlocked and
   * verifies it, skipping what is already done.
   */
  async verifiedIsolation(site, certificate, systems) {
    const find = async () => (await this.isolations(site)).certificates.find((c) => c.id === certificate);
    if ((await find()) === undefined) {
      await this.signedOk(site, "plan_isolation", "/certificates", { certificate, systems });
    }
    const planned = await find();
    if (planned.state === "draft") {
      for (const p of planned.points) {
        if (p.locked_by !== null && p.locked_by !== undefined) continue;
        await this.signedOk(site, "lock_point", `/certificates/${encodeURIComponent(certificate)}/locks`, {
          system: p.system,
          point: p.point,
        });
      }
    }
    if ((await find()).state === "applied") {
      await this.signedOk(site, "verify_isolation", `/certificates/${encodeURIComponent(certificate)}/verify`);
    }
    return find();
  }
}

/** Phase 1 (no server): migrations, pack, actors and accounts. */
function accounts(bin, db) {
  must(permo(bin, db, ["db", "migrate"]), "db migrate");
  const pin = must(permo(bin, db, ["pack", "publish", PACK_DIR]), "pack publish");
  console.log(`pack ${pin.split(" ")[0]}`);
  for (const [username, person] of Object.entries(PEOPLE)) {
    // An existing account: its password still issues a token (revoked at once).
    const probe = permo(bin, db, ["token", "issue", "--username", username, "--label", "seed check"], `${DEMO_PASSWORD}\n`);
    if (probe.ok) {
      const tokenId = probe.out.split(" ")[0];
      must(permo(bin, db, ["token", "revoke", tokenId]), "token revoke");
      console.log(`account ${username}: exists`);
      continue;
    }
    const actor = must(permo(bin, db, ["actor", "create", "--name", person.name]), "actor create");
    must(
      permo(bin, db, ["account", "create", "--actor", actor, "--username", username], `${DEMO_PASSWORD}\n`),
      `account create ${username}`,
    );
    console.log(`account ${username}: created`);
  }
}

/** Phase 2 (server running): site, roles, GAS-1 active. */
async function scenario(bin, db, base) {
  const ids = {};
  const apis = {};
  for (const username of Object.keys(PEOPLE)) {
    const api = new PermoApi(base);
    ids[username] = await api.signIn(username);
    apis[username] = api;
  }
  try {
    const root = apis.root;
    const sites = await root.get("/api/sites");
    if (!sites.some((s) => s.site === SITE)) {
      const out = must(permo(bin, db, ["pack", "publish", PACK_DIR]), "pack publish");
      const [idVersion, contentHash] = out.split(" ");
      const [id, version] = idVersion.split("@");
      await root.post("/api/sites", {
        site: SITE,
        site_model_toml: readFileSync(join(ROOT, SITE_FILE), "utf8"),
        vocabulary_toml: readFileSync(join(ROOT, VOCABULARY), "utf8"),
        packs: [{ id, version, content_hash: contentHash }],
        admins: [ids.root],
      });
      console.log(`site ${SITE}: created`);
    } else {
      console.log(`site ${SITE}: exists`);
    }

    const members = await root.get(`/api/sites/${SITE}/members`);
    const rolesOf = (actor) => members.find((m) => m.actor === actor)?.roles ?? [];
    for (const [username, person] of Object.entries(PEOPLE)) {
      for (const role of person.roles) {
        if (rolesOf(ids[username]).includes(role)) continue;
        const recorded = await root.post(`/api/sites/${SITE}/roles`, { actor: ids[username], role });
        PermoApi.expectOk(recorded, `grant ${role} to ${username}`);
        console.log(`role ${role}: granted to ${username}`);
      }
    }

    // Systems (iris, isolation authority): each defined once.
    const defined = new Set((await apis.iris.isolations(SITE)).systems.map((s) => s.id));
    for (const system of SYSTEMS) {
      if (defined.has(system.id)) {
        console.log(`system ${system.id}: exists`);
        continue;
      }
      await apis.iris.signedOk(SITE, "define_system", "/systems", { system });
      console.log(`system ${system.id}: defined`);
    }

    const permits = await root.get(`/api/sites/${SITE}/permits`);
    if (!permits.some((p) => p.id === GAS_PERMIT)) {
      // Gas-line work needs the gas supply isolated: ISO-1 is locked and
      // verified by iris, and GAS-1 joins it before it is issued.
      const iso = await apis.iris.verifiedIsolation(SITE, GAS_ISOLATION, [GAS_SYSTEM]);
      if (iso.state !== "verified") throw new Error(`${GAS_ISOLATION} is ${iso.state}, not verified`);
      console.log(`isolation ${GAS_ISOLATION}: verified (${GAS_SYSTEM})`);
      const now = Date.now();
      await apis.alice.createPermit(SITE, {
        permit: GAS_PERMIT,
        permitType: `${PACK_ID}/gas-line-work`,
        holder: ids.alice,
        volume: await spaceShape(root, "L2-plant-room"),
        start: now,
        end: now + 11 * HOUR,
        systems: [{ system: GAS_SYSTEM, need: "isolated" }],
      });
      await apis.alice.transitionOk(SITE, GAS_PERMIT, "request");
      await apis.bob.transitionOk(SITE, GAS_PERMIT, "approve");
      await apis.alice.signedOk(SITE, "join_isolation", `/permits/${GAS_PERMIT}/isolations`, {
        certificate: GAS_ISOLATION,
      });
      await apis.ivan.transitionOk(SITE, GAS_PERMIT, "issue");
      console.log(`permit ${GAS_PERMIT}: active (gas-line work, level 2 plant room)`);
    } else {
      console.log(`permit ${GAS_PERMIT}: exists`);
    }
  } finally {
    await Promise.all(Object.values(apis).map((a) => a.signOut()));
  }
}

function arg(argv, name) {
  const i = argv.indexOf(name);
  if (i === -1 || i + 1 >= argv.length) throw new Error(`missing ${name}`);
  return argv[i + 1];
}

async function main(argv) {
  const phase = argv[0];
  const bin = arg(argv, "--permo");
  const db = arg(argv, "--db");
  if (phase === "accounts") accounts(bin, db);
  else if (phase === "scenario") await scenario(bin, db, arg(argv, "--base"));
  else throw new Error("usage: demo-seed.mjs accounts|scenario --permo <bin> --db <url> [--base <url>]");
}

if (process.argv[1] !== undefined && import.meta.url === pathToFileURL(process.argv[1]).href) {
  main(process.argv.slice(2)).catch((e) => {
    console.error(`demo-seed: ${e.message}`);
    process.exit(1);
  });
}
