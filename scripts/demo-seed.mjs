#!/usr/bin/env node
// Seeds the Permo demo: the demo building, its people and a starting
// scenario (gas-line work active in the level 2 plant room, under a verified
// isolation of the level 2 gas supply; confined-space entry active at the
// level 3 roof access on a passing gas test; unsafe air in the level 1 plant
// room after a failed gas test). Used by
// scripts/demo.sh and scripts/e2e.sh; the e2e fixtures import the HTTP
// helpers below. Node standard library only.
//
//   node scripts/demo-seed.mjs accounts --permo <bin> --db <url>
//       (no server needed) applies migrations, publishes the facility pack,
//       and creates the people's actors and login accounts unless they exist.
//   node scripts/demo-seed.mjs scenario --permo <bin> --db <url> --base <http://host:port>
//       (server running) creates the demo site, grants roles; cara
//       (competency assessor) records the training the pack requires (every
//       signer's role courses and alice's holder courses, current; fiona's
//       fire watch expired last month, so her role can't be used, though she
//       can still report gas or a lost isolation); defines the
//       systems LV-2 and GAS-L2, locks and verifies isolation ISO-1 on
//       GAS-L2 and walks GAS-1 (gas-line work, level 2 plant room, joined
//       to ISO-1, after gary's passing gas test there) to Active; gary tests
//       the roof access (pass) and CSE-1 (confined-space entry there) goes
//       Active on that evidence; gary's test of the level 1 plant room fails
//       (flammable gas 14 % LEL), so its air is unsafe. Skips what exists.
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
  cara: { name: "Cara (competency assessor)", roles: ["competency-assessor"] },
};

/**
 * The demo's training, recorded by cara: passed on the 10th of the month
 * `monthsAgo` months back (UTC), lasting the course's full validity. Every
 * signer's role courses and alice's holder courses (hot work, confined-space
 * entry) are current. fiona's fire watch (valid 36 months) was passed 37
 * months ago, so it expired on the 9th of last month and her fire-watch role
 * can't be used. root needs none: the seed has the site admin do no pack
 * role's job.
 */
export const TRAINING = [
  { person: "ivan", course: "permit-issuer", monthsAgo: 5, certificate: "PI-2026-0412" },
  { person: "gary", course: "gas-testing", monthsAgo: 8, certificate: "GT-2026-0141" },
  { person: "iris", course: "isolation-authorisation", monthsAgo: 14, certificate: "IA-2025-0907" },
  { person: "alice", course: "hot-work", monthsAgo: 4, certificate: "HW-2026-0533" },
  { person: "alice", course: "confined-space-entry", monthsAgo: 4, certificate: "CSE-2026-0534" },
  { person: "fiona", course: "fire-watch", monthsAgo: 37, certificate: "FW-2023-1102" },
];

/** The 10th of the month `monthsAgo` months before `now` (UTC), as `YYYY-MM-DD`. */
export function tenthOfMonthsAgo(monthsAgo, now = Date.now()) {
  const today = new Date(now);
  return new Date(Date.UTC(today.getUTCFullYear(), today.getUTCMonth() - monthsAgo, 10)).toISOString().slice(0, 10);
}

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

/** The confined-space entry relying on a passing gas test (roof access). */
export const CSE_PERMIT = "CSE-1";
export const CSE_SPACE = "L3-roof-access";

/** The room whose gas test fails (flammable gas over its limit). */
export const UNSAFE_SPACE = "L1-plant-room";

/** The demo's gas detector (free text on every test). */
export const GAS_INSTRUMENT = "Detector GD-7, serial 4411";

/** Readings within every limit of facility-maintenance 0.4.0. */
export const CLEAR_READINGS = { o2: "20.9", lel: "0", h2s: "0", co: "0" };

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

  /** The gases, every leaf space's air, the gas tests and reports. */
  gas(site) {
    return this.get(`/api/sites/${site}/gas`);
  }

  /**
   * Records a signed gas test (gas tester) whose recorded outcome must be ok
   * (a failing reading is still an ok recording: the test's own result is a
   * fail). `readings` by gas id, decimal strings.
   */
  recordGasTest(site, { space, readings, instrument = GAS_INSTRUMENT }) {
    return this.signedOk(site, "record_gas_test", "/gas-tests", { space, readings, instrument });
  }

  /** Everyone at the site, their roles' usability and their training. */
  people(site) {
    return this.get(`/api/sites/${site}/people`);
  }

  /**
   * Records `actor` passing `course` on `passedOn` (`YYYY-MM-DD`), signed by
   * this person (a competency assessor or site admin, never the trainee);
   * without `expiresOn` the record lasts the course's full validity.
   */
  recordTraining(site, { actor, course, passedOn, expiresOn, certificate }) {
    return this.signedOk(site, "record_training", "/training", {
      actor,
      course,
      passed_on: passedOn,
      ...(expiresOn === undefined ? {} : { expires_on: expiresOn }),
      certificate,
    });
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

/** Phase 2 (server running): site, roles, training, GAS-1 and CSE-1 active, unsafe air. */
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

    // Training (cara, competency assessor), before anyone does a pack
    // role's job: each person's course recorded once.
    const trained = (await apis.cara.people(SITE)).people;
    for (const t of TRAINING) {
      const records = trained.find((p) => p.actor === ids[t.person])?.training ?? [];
      if (records.some((r) => r.course === t.course)) {
        console.log(`training ${t.course}: exists for ${t.person}`);
        continue;
      }
      await apis.cara.recordTraining(SITE, {
        actor: ids[t.person],
        course: t.course,
        passedOn: tenthOfMonthsAgo(t.monthsAgo),
        certificate: t.certificate,
      });
      console.log(`training ${t.course}: recorded for ${t.person}`);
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
      // The plant room's air, tested by gary before the work starts.
      await apis.gary.recordGasTest(SITE, { space: "L2-plant-room", readings: CLEAR_READINGS });
      console.log("gas test L2-plant-room: pass");
      await apis.ivan.transitionOk(SITE, GAS_PERMIT, "issue");
      console.log(`permit ${GAS_PERMIT}: active (gas-line work, level 2 plant room)`);
    } else {
      console.log(`permit ${GAS_PERMIT}: exists`);
    }

    // Confined-space entry needs a passing gas test of its space: gary tests
    // the roof access (out of the gas-line work's reach), then CSE-1 is
    // issued on that evidence (valid 120 minutes, then the clock suspends it).
    if (!permits.some((p) => p.id === CSE_PERMIT)) {
      await apis.gary.recordGasTest(SITE, { space: CSE_SPACE, readings: CLEAR_READINGS });
      console.log(`gas test ${CSE_SPACE}: pass`);
      const now = Date.now();
      await apis.alice.createPermit(SITE, {
        permit: CSE_PERMIT,
        permitType: `${PACK_ID}/confined-space-entry`,
        holder: ids.alice,
        volume: await spaceShape(root, CSE_SPACE),
        start: now,
        end: now + 11 * HOUR,
      });
      await apis.alice.transitionOk(SITE, CSE_PERMIT, "request");
      await apis.bob.transitionOk(SITE, CSE_PERMIT, "approve");
      await apis.ivan.transitionOk(SITE, CSE_PERMIT, "issue");
      console.log(`permit ${CSE_PERMIT}: active (confined-space entry, level 3 roof access)`);
    } else {
      console.log(`permit ${CSE_PERMIT}: exists`);
    }

    // A failed test in the level 1 plant room: flammable gas over its limit,
    // so the room's air is unsafe (and hot work near it blocked) until a
    // passing test. Its reach misses the roof access, so CSE-1 carries on.
    const failed = (await root.gas(SITE)).tests.some(
      (t) => t.space === UNSAFE_SPACE && t.outcome.result === "fail",
    );
    if (!failed) {
      await apis.gary.recordGasTest(SITE, { space: UNSAFE_SPACE, readings: { ...CLEAR_READINGS, lel: "14" } });
      console.log(`gas test ${UNSAFE_SPACE}: fail (flammable gas 14 % LEL)`);
    } else {
      console.log(`gas test ${UNSAFE_SPACE}: failed test exists`);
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
