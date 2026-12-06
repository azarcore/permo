import { describe, expect, it } from "vitest";
import { ARTICLES, articleById } from "./articles";
import { staticHelpContext } from "./context";
import { textOf, type Article, type ScreenId } from "./model";

const ctx = staticHelpContext();

/** Every screen id; a `Record` so a new `ScreenId` fails to compile here until listed. */
const SCREENS: Record<ScreenId, true> = {
  sites: true,
  overview: true,
  map: true,
  permits: true,
  permit: true,
  check: true,
  overrides: true,
  me: true,
  areas: true,
  isolations: true,
  gas: true,
  people: true,
  help: true,
};

const GUIDE_IDS = [
  "getting-around",
  "roles-and-training",
  "requesting-a-permit",
  "approving-and-issuing",
  "signing",
  "running-work",
  "check-here",
  "areas",
  "isolations",
  "gas-tests",
  "people-and-training",
  "emergency-override",
  "using-help",
] as const;

/** Help keys whose subject an emergency override can never cover. */
const NO_OVERRIDE_KEYS = [
  "AtmosphereUnsafe",
  "atmosphere-unsafe",
  "TrainingNotCurrent",
  "HolderTrainingNotCurrent",
  "blocked-step",
];

function bodyText(a: Article): string {
  const out: string[] = [];
  for (const b of a.body) {
    if (b.kind === "p" || b.kind === "note") out.push(textOf(b.text, ctx));
    else if (b.kind === "steps") out.push(...b.items.map((i) => textOf(i, ctx)));
    else if (b.kind === "who" && b.text) out.push(textOf(b.text, ctx));
  }
  return out.join("\n");
}

function guide(id: string): Article {
  const a = articleById(id);
  if (!a) throw new Error(`no article ${id}`);
  return a;
}

function linksTo(a: Article, id: string): boolean {
  return a.body.some((b) => b.kind === "links" && b.articles.includes(id));
}

describe("guide articles", () => {
  it("every_screen_has_a_guide_article", () => {
    for (const screen of Object.keys(SCREENS) as ScreenId[]) {
      const owners = ARTICLES.filter((a) => a.kind === "guide" && a.screens?.includes(screen));
      expect(owners.map((a) => a.id), `screen ${screen}`).toHaveLength(1);
    }
  });

  it("has every guide article, one per job", () => {
    for (const id of GUIDE_IDS) {
      const a = articleById(id);
      expect(a, id).toBeDefined();
      expect(a?.kind).toBe("guide");
    }
    expect(articleById("running-work")?.screens).toContain("permit");
  });

  it("names only shipped role ids in its who lines", () => {
    const shipped = new Set([
      "requester",
      "area-authority",
      "issuer",
      "fire-watch",
      "gas-tester",
      "isolation-authority",
      "competency-assessor",
      "override-authority",
      "site-admin",
    ]);
    for (const a of ARTICLES) {
      for (const b of a.body) {
        if (b.kind === "who") for (const r of b.roles) expect(shipped.has(r), `${a.id}: ${r}`).toBe(true);
      }
      if (a.audience !== "everyone") for (const r of a.audience) expect(shipped.has(r), `${a.id}: ${r}`).toBe(true);
    }
  });

  it("states what an emergency override never covers", () => {
    const text = bodyText(guide("emergency-override")).toLowerCase();
    expect(text).toMatch(/an override never covers unsafe air[^.]*training is not current/);
    expect(text).toMatch(/every override is signed, recorded in the site log, and listed in the overrides report/);
  });

  it("does_not_overstate_override_protection", () => {
    // SR-OVR-001: red re-checks (a clash, a closed area) do not suspend overridden work.
    for (const id of ["emergency-override", "running-work"]) {
      const text = bodyText(guide(id)).toLowerCase();
      expect(text, id).toMatch(/a new clash or a closed area does not suspend/);
      expect(text, id).toMatch(/unsafe air, a gas test that no longer counts, (an isolation it joined reported lost|a lost isolation),? or a lockout of a system it needs live/);
      expect(text, id).not.toMatch(/suspended like any other work/);
    }
    expect(bodyText(guide("emergency-override")).toLowerCase()).toMatch(/can still suspend it/);
  });

  it("says stopping work never needs current training", () => {
    for (const id of ["roles-and-training", "running-work"]) {
      expect(bodyText(guide(id)).toLowerCase(), id).toContain("never needs current training");
    }
  });

  it("final_review_copy_corrections", () => {
    const all = (id: string) => bodyText(articleById(id) as Article);
    // Suspending needs the role: the qualifier is on every statement of it.
    expect(ARTICLES.map((a) => bodyText(a)).join("\n")).not.toContain("You can still suspend work");
    // Only Issue, Resume and Accept handover get a line; other steps are simply not offered.
    const missing = ARTICLES.map((a) => bodyText(a)).join("\n");
    expect(missing).toContain("the permit shows a line saying which course is missing and whose");
    expect(missing).toContain("the button is simply not offered");
    // An ended gas-tested permit expires and still needs closing.
    expect(all("gas-tests")).toContain("An area authority must still close it");
    expect(all("gas-tests")).not.toContain("closed once its time ends");
    // The admin stands in for the isolation authority's steps, not "the isolation steps".
    for (const a of ARTICLES) {
      expect(bodyText(a), a.id).not.toContain("the isolation steps, and closing");
    }
    expect(all("roles-and-training")).toContain("the isolation authority's steps (define, plan, lock, verify, remove)");
    // Overrides and Areas are for named roles, not "safety managers".
    expect(all("getting-around")).toContain("site admins and area authorities also see Overrides and Areas");
  });

  it("no_bypass_advice", () => {
    const bypass = /\b(use|request|ask for) an (emergency )?override\b/i;
    for (const a of ARTICLES) {
      const subjectNeverCovered = a.answers?.some((k) => NO_OVERRIDE_KEYS.includes(k)) ?? false;
      if (subjectNeverCovered) {
        expect(linksTo(a, "emergency-override"), a.id).toBe(false);
        expect(bodyText(a), a.id).not.toMatch(bypass);
      }
      if (a.kind === "guide") expect(bodyText(a), a.id).not.toMatch(bypass);
    }
  });
});
