// The source half of the safety-colour guard (theme.test.ts checks the
// stylesheets). With Tailwind, colour also lives in JSX class names, so a
// safety colour utility (`bg-verdict-ok`, `text-verdict-no-bg`,
// `border-emergency`, …) may appear only in the files listed below.

import { readdirSync, readFileSync } from "node:fs";
import { join, relative, resolve, sep } from "node:path";
import { describe, expect, it } from "vitest";

/**
 * The only source files (relative to `src/`) allowed to use a safety colour
 * utility: the verdict, plan room, answer, 3D legend, space list,
 * phone-verdict, override and countdown components.
 *
 * `permits/PermitDetail.tsx` is listed for its "Right now" verdict and its
 * override block only; nothing else in that file may use a safety colour
 * (reviewers check this, the scan works per file).
 *
 * Grey (`verdict-unk`, `verdict-unk-bg`) is not a safety colour and is not
 * restricted. `components/ui` (shadcn/ui as shipped) and tests are not scanned.
 */
export const SAFETY_UTILITY_FILES: readonly string[] = [
  "verdict/Verdict.tsx",
  "map/PlanSheets.tsx",
  "map/AnswerPanel.tsx",
  "map/Scene3D.tsx",
  "map/SpaceList.tsx",
  "check/PhoneVerdict.tsx",
  "override/OverrideDialog.tsx",
  "override/Countdown.tsx",
  "override/OverridesReport.tsx",
  "permits/PermitDetail.tsx",
];

export const SAFETY_UTILITY =
  /\b(?:bg|text|border|ring|fill|stroke|outline|from|to|via)-(?:verdict-(?:ok|ctl|no)(?:-bg)?|emergency)\b/;

const SRC = __dirname;

function sources(dir: string): string[] {
  const out: string[] = [];
  for (const entry of readdirSync(dir, { withFileTypes: true })) {
    const full = join(dir, entry.name);
    const rel = relative(SRC, full).split(sep).join("/");
    if (entry.isDirectory()) {
      if (rel === "components/ui") continue;
      out.push(...sources(full));
    } else if (entry.name.endsWith(".tsx") && !/\.test\.tsx$/.test(entry.name)) {
      out.push(rel);
    }
  }
  return out;
}

/** Files (outside the allow-list) whose text uses a safety colour utility. */
export function safetyUtilityViolations(files: Record<string, string>): string[] {
  return Object.entries(files)
    .filter(([rel, text]) => !SAFETY_UTILITY_FILES.includes(rel) && SAFETY_UTILITY.test(text))
    .map(([rel]) => rel);
}

const EIGHT_TOKENS: Record<string, string> = {
  ok: "#1E7A4C",
  "ok-bg": "#E3F2EA",
  ctl: "#A35F00",
  "ctl-bg": "#FBEFD9",
  no: "#B0281F",
  "no-bg": "#FBE5E2",
  unk: "#7D8790",
  "unk-bg": "#ECEEF0",
};

/**
 * Requests a stylesheet would make to another origin: `url(http…)` and
 * `@import` of an http(s) URL. Comments are ignored (licence notices keep
 * their links; a URL in a comment fetches nothing).
 */
export function externalFetches(css: string): string[] {
  const text = css.replace(/\/\*[\s\S]*?\*\//g, "");
  return [...text.matchAll(/url\(\s*(['"]?)https?:[^)]*\)|@import[^;]*https?:[^;]*;/gi)].map((m) => m[0]);
}

const read = (name: string) => readFileSync(resolve(SRC, name), "utf8");
const uncomment = (css: string) => css.replace(/\/\*[\s\S]*?\*\//g, "");

/** The bodies of every top-level `:root { … }` rule. */
function rootBody(css: string): string {
  return [...uncomment(css).matchAll(/(?:^|[;}])\s*:root\s*\{([^}]*)\}/g)].map((m) => m[1] ?? "").join("\n");
}

describe("safety colour guard (source)", () => {
  it("safety_utilities_only_in_allowed_files", () => {
    const files = Object.fromEntries(sources(SRC).map((rel) => [rel, read(rel)]));
    expect(Object.keys(files).length).toBeGreaterThan(20);
    const bad = safetyUtilityViolations(files);
    expect(bad, `safety colour utility outside the allow-list: ${bad.join(", ")}`).toEqual([]);
  });

  it("the_scan_catches_a_safety_utility_in_a_frame_file", () => {
    // The guard itself: a count badge or live dot in a safety colour fails.
    expect(safetyUtilityViolations({ "app/Shell.tsx": '<Badge className="bg-verdict-ok">3</Badge>' })).toEqual([
      "app/Shell.tsx",
    ]);
    expect(safetyUtilityViolations({ "live/LiveIndicator.tsx": 'cn("text-emergency")' })).toEqual([
      "live/LiveIndicator.tsx",
    ]);
    expect(safetyUtilityViolations({ "app/TabBar.tsx": '"hover:border-verdict-ctl-bg"' })).toEqual(["app/TabBar.tsx"]);
    // Allowed files, grey and look-alikes pass.
    expect(safetyUtilityViolations({ "verdict/Verdict.tsx": '"bg-verdict-no text-verdict-no-bg"' })).toEqual([]);
    expect(safetyUtilityViolations({ "app/Shell.tsx": '"bg-verdict-unk text-verdict-unk-bg bg-primary"' })).toEqual([]);
  });

  it("index_css_defines_tokens", () => {
    const body = rootBody(read("index.css"));
    for (const [name, hex] of Object.entries(EIGHT_TOKENS)) {
      const m = new RegExp(`--${name}:\\s*([^;]+);`).exec(body);
      expect(m, `--${name} missing from index.css :root`).not.toBeNull();
      expect((m?.[1] ?? "").trim().toLowerCase(), `--${name}`).toBe(hex.toLowerCase());
    }
    for (const name of ["primary", "background", "foreground", "border"])
      expect(body, `--${name} missing from index.css :root`).toMatch(new RegExp(`--${name}:\\s*[^;]+;`));
    // Tailwind colour names for the safety tokens.
    const css = uncomment(read("index.css"));
    for (const name of [...Object.keys(EIGHT_TOKENS).map((n) => `verdict-${n}`), "emergency"])
      expect(css, `--color-${name}`).toMatch(new RegExp(`--color-${name}:\\s*[^;]+;`));
  });

  it("base_focus_visible_rule_exists", () => {
    // Nothing is ever left without a visible focus (a control's own focus
    // utility wins over it).
    const css = uncomment(read("index.css"));
    expect(css).toMatch(/@layer base\s*\{[\s\S]*:focus-visible\s*\{[^}]*outline:\s*2px solid var\(--ring\)/);
  });

  it("no_external_urls_in_styles", () => {
    for (const name of ["index.css", "theme.css"]) expect(externalFetches(read(name)), name).toEqual([]);
  });

  it("the_url_check_ignores_comments_and_catches_fetches", () => {
    // A licence notice's link is text, not a request.
    expect(externalFetches("/*! tailwindcss | MIT License | https://tailwindcss.com */ a { color: red; }")).toEqual([]);
    expect(externalFetches('@import "./theme.css" layer(legacy); b { background: url(./x.png); }')).toEqual([]);
    expect(externalFetches("a { background: url(https://x) }")).toHaveLength(1);
    expect(externalFetches("a { background: url( 'http://x/y.png') }")).toHaveLength(1);
    expect(externalFetches('@import url("https://fonts.example/css");')).toHaveLength(1);
    expect(externalFetches('@import "https://fonts.example/css";')).toHaveLength(1);
  });
});
