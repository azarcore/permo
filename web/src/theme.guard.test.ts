// The source half of the safety-colour guard (theme.test.ts checks the
// stylesheets). With Tailwind, colour also lives in JSX class names, so a
// safety colour in any form may appear only in the files listed below: a
// utility with any prefix (`bg-verdict-ok`, `text-verdict-no-bg`,
// `border-emergency`, `decoration-verdict-ctl`, …), an arbitrary value or
// inline style naming a safety token (`shadow-[inset_4px_0_0_var(--emergency)]`,
// `text-[var(--no)]`, `style={{ fill: "var(--ok)" }}`) or one of the six
// safety hexes (`bg-[#B0281F]`).

import { readdirSync, readFileSync } from "node:fs";
import { join, relative, resolve, sep } from "node:path";
import { describe, expect, it } from "vitest";

/**
 * The only source files (relative to `src/`) allowed to use a safety colour
 * utility: the verdict, plan room, mini-map room, answer, 3D legend, phone-verdict,
 * override, overrides report and countdown components.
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
  "map/MiniMap.tsx",
  "map/AnswerPanel.tsx",
  "map/Scene3D.tsx",
  "check/PhoneVerdict.tsx",
  "override/OverrideDialog.tsx",
  "override/Countdown.tsx",
  "override/OverridesReport.tsx",
  "permits/PermitDetail.tsx",
];

/** A Tailwind utility of a safety colour, whatever its prefix (`bg-`, `shadow-`, `decoration-`, …). */
export const SAFETY_UTILITY = /[a-z0-9]-(?:verdict-(?:ok|ctl|no)(?:-bg)?|emergency)(?![\w-])/i;

/** A safety token named in CSS: `var(--ok)`, `var(--no-bg)`, `var(--emergency)` (arbitrary values, inline styles). */
export const SAFETY_VAR = /var\(\s*--(?:ok|ctl|no|emergency)(?:-bg)?\s*[,)]/i;

/** The six safety hexes, any case. */
export const SAFETY_HEX = /#(?:1E7A4C|E3F2EA|A35F00|FBEFD9|B0281F|FBE5E2)(?![0-9a-f])/i;

/** Whether a source text uses a safety colour in any form. */
export function usesSafetyColour(text: string): boolean {
  return SAFETY_UTILITY.test(text) || SAFETY_VAR.test(text) || SAFETY_HEX.test(text);
}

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

/** Files (outside the allow-list) whose text uses a safety colour in any form. */
export function safetyUtilityViolations(files: Record<string, string>): string[] {
  return Object.entries(files)
    .filter(([rel, text]) => !SAFETY_UTILITY_FILES.includes(rel) && usesSafetyColour(text))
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
 * Requests a stylesheet would make to another origin: `url(http…)`,
 * protocol-relative `url(//host…)` and `@import` of such a URL. Comments are
 * ignored (licence notices keep their links; a URL in a comment fetches
 * nothing).
 */
export function externalFetches(css: string): string[] {
  const text = css.replace(/\/\*[\s\S]*?\*\//g, "");
  return [
    ...text.matchAll(/url\(\s*(['"]?)(?:https?:|\/\/)[^)]*\)|@import[^;]*(?:https?:|['"(]\s*\/\/)[^;]*;/gi),
  ].map((m) => m[0]);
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

  it("the_scan_catches_every_form_of_a_safety_colour", () => {
    const caught = (text: string) => safetyUtilityViolations({ "app/Shell.tsx": text });
    // Arbitrary values.
    expect(caught('"shadow-[inset_4px_0_0_var(--emergency)]"')).toEqual(["app/Shell.tsx"]);
    expect(caught('"text-[var(--no)]"')).toEqual(["app/Shell.tsx"]);
    expect(caught('"bg-[var(--ok-bg)]"')).toEqual(["app/Shell.tsx"]);
    expect(caught('"border-[var(--ctl,_red)]"')).toEqual(["app/Shell.tsx"]);
    // The six safety hexes, any case.
    for (const hex of ["#1E7A4C", "#e3f2ea", "#A35F00", "#fbefd9", "#B0281F", "#FBE5E2"])
      expect(caught(`"bg-[${hex}]"`), hex).toEqual(["app/Shell.tsx"]);
    // Inline styles.
    expect(caught('style={{ fill: "var(--ok)" }}')).toEqual(["app/Shell.tsx"]);
    expect(caught('style={{ color: "var( --no-bg )" }}')).toEqual(["app/Shell.tsx"]);
    // Other prefixes and variants.
    expect(caught('"decoration-verdict-no"')).toEqual(["app/Shell.tsx"]);
    expect(caught('"shadow-emergency/40"')).toEqual(["app/Shell.tsx"]);
    expect(caught('"hover:accent-verdict-ok"')).toEqual(["app/Shell.tsx"]);
    // Not safety colours: grey, blue, the action ring, look-alike tokens and hexes, words.
    expect(caught('"text-[var(--unk)] bg-[var(--primary)] ring-ring var(--notice) var(--okay)"')).toEqual([]);
    expect(caught('"bg-[#1E7A4CFF0] bg-[#2563EB]"')).toEqual([]);
    expect(caught("// the emergency override; answer__verdict--ok")).toEqual([]);
    // The allow-listed files keep their uses.
    expect(
      safetyUtilityViolations({
        "override/OverridesReport.tsx": '"shadow-[inset_4px_0_0_var(--emergency)]"',
        "map/PlanSheets.tsx": 'style={{ fill: "var(--ctl-bg)" }}',
      }),
    ).toEqual([]);
  });

  it("space_list_is_not_allow_listed", () => {
    // It uses no safety colour, so it has no place on the list.
    expect(SAFETY_UTILITY_FILES).not.toContain("map/SpaceList.tsx");
    expect(usesSafetyColour(read("map/SpaceList.tsx"))).toBe(false);
  });

  it("dark_variant_follows_a_class_not_the_device", () => {
    // Light only: dark: utilities follow a .dark class nothing sets.
    expect(uncomment(read("index.css"))).toMatch(/@custom-variant dark \(&:is\(\.dark \*\)\);/);
    expect(readFileSync(resolve(SRC, "../index.html"), "utf8")).toMatch(
      /<meta name="color-scheme" content="light" \/>/,
    );
  });

  it("borderless_focus_rings_are_full_strength", () => {
    // A half-strength ring (~2:1) is not a visible focus on a borderless item.
    // shadcn/ui's primitives (components/ui) are scanned too: every button,
    // field and badge gets a full ring.
    const ui = readdirSync(join(SRC, "components/ui"))
      .filter((n) => n.endsWith(".tsx"))
      .map((n) => `components/ui/${n}`);
    expect(ui.length).toBeGreaterThan(10);
    const files = Object.fromEntries([...sources(SRC), ...ui].map((rel) => [rel, read(rel)]));
    const weak = Object.entries(files)
      .filter(([, text]) => /focus-visible:ring-ring\/\d+/.test(text))
      .map(([rel]) => rel);
    expect(weak).toEqual([]);
    for (const rel of [
      "app/Sidebar.tsx",
      "app/TabBar.tsx",
      "screens/Overview.tsx",
      "components/ui/button.tsx",
      "components/ui/input.tsx",
      "components/ui/badge.tsx",
    ])
      expect(files[rel], rel).toMatch(/focus-visible:ring-ring(?![\w/-])/);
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

  it("index_css_defines_soft_tokens", () => {
    // Spec §2b, "Soft product": surfaces, radii and the canvas shadow.
    const body = rootBody(read("index.css"));
    const SOFT: Record<string, string> = {
      "canvas-shadow": "0 1px 2px rgba(20,23,43,.05), 0 10px 40px rgba(20,23,43,.06)",
      tile: "#f7f8fc",
      hairline: "#edeef5",
      "icon-tile": "#eceef6",
      canvas: "#f6f7fb",
      foreground: "#14172b",
      "muted-foreground": "#5b6078",
      primary: "#2563eb",
    };
    for (const [name, value] of Object.entries(SOFT)) {
      const m = new RegExp(`--${name}:\\s*([^;]+);`).exec(body);
      expect(m, `--${name} missing from index.css :root`).not.toBeNull();
      expect((m?.[1] ?? "").trim().toLowerCase(), `--${name}`).toBe(value);
    }
    // Tailwind radii: rounded-xl 12, rounded-2xl 18, rounded-3xl 24.
    const css = uncomment(read("index.css"));
    for (const [name, px] of [["xl", 12], ["2xl", 18], ["3xl", 24]] as const)
      expect(css, `--radius-${name}`).toMatch(new RegExp(`--radius-${name}:\\s*${px}px;`));
    // Plus Jakarta Sans, self-hosted.
    expect(css).toMatch(/--font-sans:\s*"Plus Jakarta Sans Variable"/);
    expect(read("main.tsx")).toContain('import "@fontsource-variable/plus-jakarta-sans";');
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
    // Protocol-relative URLs fetch from another origin too.
    expect(externalFetches("a { background: url(//cdn.example/x.png) }")).toHaveLength(1);
    expect(externalFetches("a { background: url( '//cdn.example/x.png') }")).toHaveLength(1);
    expect(externalFetches('@import "//fonts.example/css";')).toHaveLength(1);
    expect(externalFetches('@import url(//fonts.example/css);')).toHaveLength(1);
  });
});
