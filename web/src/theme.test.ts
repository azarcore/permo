import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { describe, expect, it } from "vitest";

import { ICON_CLASSES, VERDICT_CLASSES } from "./verdict/Verdict";

// Both stylesheets: index.css (Tailwind, shadcn/ui tokens, verdict tokens)
// and theme.css (plan sheets and 3D only).
const STYLESHEETS = ["index.css", "theme.css"];
const css = STYLESHEETS.map((f) => readFileSync(resolve(__dirname, f), "utf8"))
  .join("\n")
  .replace(/\/\*[\s\S]*?\*\//g, "");

const TOKENS: Record<string, string> = {
  paper: "#F2F4F5",
  sheet: "#FFFFFF",
  ink: "#18202B",
  "ink-2": "#4A5563",
  line: "#C9D1D8",
  draw: "#7E8C99",
  // Indigo is gone: the action colour is the blue --primary.
  act: "var(--primary)",
  ok: "#1E7A4C",
  "ok-bg": "#E3F2EA",
  ctl: "#A35F00",
  "ctl-bg": "#FBEFD9",
  no: "#B0281F",
  "no-bg": "#FBE5E2",
  unk: "#7D8790",
  "unk-bg": "#ECEEF0",
  "r-s": "4px",
  "r-m": "10px",
};

// The 3D view's blueprint sheet (spec §2c): drawing colours, not safety colours.
const BLUEPRINT: Record<string, string> = {
  "bp-sheet": "#0F3E7C",
  "bp-ink": "#EAF2FF",
  "bp-ink-2": "#ADC0DA",
  "bp-line": "#728FB7",
  "bp-grid-major": "#2C558C",
  "bp-grid-minor": "#1B4883",
  "bp-slab": "#1D4A84",
};
const SAFETY = ["ok", "ok-bg", "ctl", "ctl-bg", "no", "no-bg"];
const SAFETY_HEXES = SAFETY.map((n) => (TOKENS[n] ?? "").toLowerCase());
const ALLOWED = /verdict|override|emergency|room--|:root/;

interface Rule {
  selector: string;
  body: string;
}

/**
 * Flat list of rules, descending into @media/@supports/@layer blocks.
 * Statements (`@import …;`) before a rule are not part of its selector;
 * `@theme` blocks hold declarations, not rules, and are skipped.
 */
function rules(text: string): Rule[] {
  const out: Rule[] = [];
  let i = 0;
  const walk = (end: number): void => {
    while (i < end) {
      const open = text.indexOf("{", i);
      if (open < 0 || open >= end) return;
      const head = (text.slice(i, open).split(";").pop() ?? "").trim();
      let depth = 1;
      let j = open + 1;
      while (depth > 0 && j < text.length) {
        if (text[j] === "{") depth++;
        else if (text[j] === "}") depth--;
        j++;
      }
      if (head.startsWith("@media") || head.startsWith("@supports") || head.startsWith("@layer")) {
        i = open + 1;
        walk(j - 1);
        i = j;
      } else {
        if (!head.startsWith("@")) out.push({ selector: head, body: text.slice(open + 1, j - 1) });
        i = j;
      }
    }
  };
  walk(text.length);
  return out;
}

const all = rules(css);
const rootRules = all.filter((r) => r.selector.split(",").every((s) => s.trim() === ":root"));

/** Safety tokens plus every custom property whose :root value reaches one. */
function safetyProps(): Set<string> {
  const props = new Set([...SAFETY.map((n) => `--${n}`), "--emergency"]);
  const defs: [string, string][] = [];
  for (const r of rootRules)
    for (const m of r.body.matchAll(/(--[\w-]+)\s*:\s*([^;]+);/g)) defs.push([m[1] ?? "", m[2] ?? ""]);
  let changed = true;
  while (changed) {
    changed = false;
    for (const [name, value] of defs) {
      if (props.has(name)) continue;
      const refs = [...value.matchAll(/var\((--[\w-]+)/g)].some((m) => props.has(m[1] ?? ""));
      const hex = SAFETY_HEXES.some((h) => value.toLowerCase().includes(h));
      if (refs || hex) {
        props.add(name);
        changed = true;
      }
    }
  }
  return props;
}

describe("theme tokens", () => {
  it("blueprint_tokens_defined", () => {
    const rootBody = rootRules.map((r) => r.body).join("\n");
    for (const [name, value] of Object.entries(BLUEPRINT)) {
      const m = new RegExp(`--${name}:\\s*([^;]+);`).exec(rootBody);
      expect(m, `--${name} missing from :root`).not.toBeNull();
      expect((m?.[1] ?? "").trim().toLowerCase(), `--${name}`).toBe(value.toLowerCase());
    }
    // The scene's fallbacks carry the same values.
    const src = readFileSync(resolve(__dirname, "map/Scene3D.tsx"), "utf8");
    for (const [name, value] of Object.entries(BLUEPRINT)) {
      expect(src.toLowerCase(), `--${name} fallback`).toContain(`"--${name}": "${value.toLowerCase()}"`);
    }
  });

  it("defines_every_token", () => {
    const rootBody = rootRules.map((r) => r.body).join("\n");
    for (const [name, value] of Object.entries(TOKENS)) {
      const m = new RegExp(`--${name}:\\s*([^;]+);`).exec(rootBody);
      expect(m, `--${name} missing from :root`).not.toBeNull();
      expect((m?.[1] ?? "").trim().toLowerCase(), `--${name}`).toBe(value.toLowerCase());
    }
  });

  it("safety_hexes_only_in_verdict_or_override_rules", () => {
    const props = safetyProps();
    const bad: string[] = [];
    for (const r of all) {
      if (ALLOWED.test(r.selector)) continue;
      const lower = r.body.toLowerCase();
      const usesHex = SAFETY_HEXES.some((h) => lower.includes(h));
      const usesVar = [...r.body.matchAll(/var\((--[\w-]+)/g)].some((m) => props.has(m[1] ?? ""));
      if (usesHex || usesVar) bad.push(r.selector);
    }
    expect(bad, `safety colour used outside verdict/override rules: ${bad.join(" | ")}`).toEqual([]);
  });

  it("unknown_verdict_is_dotted_with_an_ink_icon_on_grey", () => {
    // The verdict badge is styled in Verdict.tsx (Tailwind), not here.
    const own = VERDICT_CLASSES.unknown.split(" ");
    expect(own).toContain("border-dotted");
    expect(own).toContain("bg-verdict-unk-bg");
    const icon = ICON_CLASSES.unknown.split(" ");
    expect(icon).toContain("bg-verdict-unk-bg");
    expect(icon).toContain("text-foreground");
    // Never a safety colour, never white on grey.
    expect(`${VERDICT_CLASSES.unknown} ${ICON_CLASSES.unknown}`).not.toMatch(/verdict-(ok|ctl|no)|text-white/);
  });

  it("plan_overlays_use_ink_not_the_action_colour", () => {
    for (const sel of [".plan__volume .plan__outline, .plan__area .plan__outline", ".plan__area .plan__outline", ".plan__id"]) {
      const r = all.find((x) => x.selector.replace(/\s+/g, " ") === sel);
      expect(r, sel).toBeDefined();
      expect(r?.body, sel).not.toContain("--act");
    }
  });

  it("scene_fallback_colours_match_the_token_table", () => {
    const src = readFileSync(resolve(__dirname, "map/Scene3D.tsx"), "utf8");
    const block = /TOKEN_FALLBACK[^{]*\{([^}]*)\}/.exec(src)?.[1] ?? "";
    const pairs = [...block.matchAll(/"--([\w-]+)":\s*"(#[0-9A-Fa-f]{6})"/g)];
    expect(pairs.length).toBeGreaterThan(0);
    for (const m of pairs) expect((m[2] ?? "").toLowerCase(), `--${m[1]}`).toBe(((TOKENS[m[1] ?? ""] ?? BLUEPRINT[m[1] ?? ""]) ?? "").toLowerCase());
  });

  it("hero_gradient_is_tokens", () => {
    // Spec §2b: linear-gradient(120deg, #EEF4FF 0%, #F5F0FF 55%, #FFF6EE 100%), from tokens.
    expect(css).toMatch(/--hero-from:\s*#eef4ff;/i);
    expect(css).toMatch(/--hero-via:\s*#f5f0ff;/i);
    expect(css).toMatch(/--hero-to:\s*#fff6ee;/i);
    expect(css).toMatch(
      /--hero-gradient:\s*linear-gradient\(120deg,\s*var\(--hero-from\) 0%,\s*var\(--hero-via\) 55%,\s*var\(--hero-to\) 100%\);/,
    );
    const overview = readFileSync(resolve(__dirname, "screens/Overview.tsx"), "utf8");
    expect(overview).toContain("bg-(image:--hero-gradient)");
    expect(overview).not.toMatch(/#(EEF4FF|F5F0FF|FFF6EE)/i);
  });

  it("no_external_urls", () => {
    expect(css).not.toMatch(/url\(\s*["']?https?:/i);
    expect(css).not.toMatch(/@import\s+url\(\s*["']?http/i);
    expect(css).not.toMatch(/@import\s+["']?https?:/i);
  });
});
