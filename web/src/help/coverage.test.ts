import { describe, expect, it } from "vitest";
import { REASON_FAMILIES } from "../outcome/phrases";
import { ARTICLES, answerFor, articleById } from "./articles";
import { staticHelpContext } from "./context";
import names from "./errorNames.json";
import { textOf, type Article } from "./model";

const ctx = staticHelpContext();

const FIXED_KEYS = ["blocked-step", "override-blocked", "generic"];

/** Refusals and reason families that each get an answer of their own (spec §7.1). */
const OWN_ANSWER_KEYS = [
  "Forbidden",
  "TrainingNotCurrent",
  "HolderTrainingNotCurrent",
  "InvalidTransition",
  "Blocked",
  "ControlsNotConfirmed",
  "IsolationNotVerified",
  "JoinedToLostIsolation",
  "SystemLockedOut",
  "GasEvidenceMissing",
  "AtmosphereUnsafe",
  "InvalidOverride",
  "SelfRecording",
  "LastAdmin",
  "NotHolder",
  "NoSiteRole",
  ...REASON_FAMILIES,
];

const REQUIRED_FAQ_IDS = [
  "generic",
  "why-red",
  "training-expired-what-can-i-do",
  "button-missing",
  "unsafe-floor",
  "who-can-fix-this",
  "no-role-at-this-site",
];

const FAQS = ARTICLES.filter((a) => a.kind === "faq");

function answeredBy(key: string): Article[] {
  return FAQS.filter((a) => a.answers?.includes(key));
}

function bodyText(a: Article): string {
  const out: string[] = [];
  for (const b of a.body) {
    if (b.kind === "p" || b.kind === "note") out.push(textOf(b.text, ctx));
    else if (b.kind === "steps") out.push(...b.items.map((i) => textOf(i, ctx)));
    else if (b.kind === "who" && b.text) out.push(textOf(b.text, ctx));
  }
  return out.join("\n");
}

describe("help coverage", () => {
  it("every_error_name_has_an_answer", () => {
    const missing = (names as string[]).filter((n) => answeredBy(n).length === 0);
    expect(missing).toEqual([]);
  });

  it("every_reason_family_has_an_answer", () => {
    const missing = REASON_FAMILIES.filter((f) => answeredBy(f).length === 0);
    expect(missing).toEqual([]);
  });

  it("fixed_keys_have_answers", () => {
    for (const k of FIXED_KEYS) expect(answeredBy(k).map((a) => a.id), k).toHaveLength(1);
  });

  it("answers_are_unique", () => {
    const seen = new Map<string, string>();
    for (const a of ARTICLES) {
      for (const k of a.answers ?? []) {
        expect(seen.get(k), `${k} answered by ${seen.get(k)} and ${a.id}`).toBeUndefined();
        seen.set(k, a.id);
      }
    }
    for (const a of ARTICLES) if (a.answers !== undefined) expect(a.kind, a.id).toBe("faq");
  });

  it("answers an unknown code with the generic article", () => {
    const a = answerFor("Zzz");
    expect(a.id).toBe("generic");
    expect(a.answers).toEqual(["generic"]);
    expect(bodyText(a)).toBe(
      "Permo refused this step. The lines above say why. A site admin can explain the rule that applies.",
    );
  });

  it("has the required FAQ articles", () => {
    for (const id of REQUIRED_FAQ_IDS) expect(articleById(id)?.kind, id).toBe("faq");
  });

  it("gives each safety refusal and reason family an answer of its own", () => {
    for (const k of OWN_ANSWER_KEYS) {
      const [a] = answeredBy(k);
      expect(a?.answers, k).toEqual([k]);
    }
  });

  it("lists what someone with lapsed training can still do", () => {
    // SR-CMP-003: the risk-reducing actions, exactly.
    const text = bodyText(articleById("training-expired-what-can-i-do") as Article).toLowerCase();
    for (const action of [
      "suspend",
      "cancel",
      "reject",
      "complete",
      "close a permit",
      "close an area",
      "leave an isolation",
      "report a lost isolation",
      "report gas",
      "record a failing or incomplete gas test",
      "withdraw",
    ]) {
      expect(text, action).toContain(action);
    }
    expect(text).toContain("never needs current training");
  });

  it("explains why a room stays red under an unsafe floor", () => {
    const text = bodyText(articleById("unsafe-floor") as Article).toLowerCase();
    expect(text).toMatch(/marks the floor itself/);
    expect(text).toMatch(/until the floor is tested clear/);
  });

  it("states the cancel and expiry rules plainly", () => {
    const text = bodyText(answerFor("InvalidTransition")).toLowerCase();
    expect(text).toContain("only a draft or an approved permit can be cancelled");
    expect(text).toContain("a requested permit is rejected by an area authority");
    expect(text).toMatch(/expired permit[^.]*must still be closed/);
  });

  it("never suggests an override for what an override can't cover", () => {
    for (const k of ["SystemLockedOut", "GasEvidenceMissing", "IsolationNotVerified", "JoinedToLostIsolation", "system-locked-out"]) {
      expect(bodyText(answerFor(k)).toLowerCase(), k).toContain("an emergency override never covers");
    }
  });
});
