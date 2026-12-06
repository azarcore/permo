// A screen without a help article fails the tests (help design §7.7.7): every
// source file that renders a <PageHeader> must pass it `help`, except the
// screens named below on purpose.

import { readdirSync, readFileSync } from "node:fs";
import { join, relative, resolve, sep } from "node:path";
import { describe, expect, it } from "vitest";

/** Files (relative to `src/`) allowed to render a PageHeader with no `help`. */
const NO_HELP_HEADER: readonly string[] = [
  // The site picker is not inside a site; help is site-scoped (ruling P2).
  "screens/SitePicker.tsx",
];

const SRC = resolve(__dirname, "..");

function sources(dir: string): string[] {
  return readdirSync(dir, { withFileTypes: true }).flatMap((e) => {
    const p = join(dir, e.name);
    if (e.isDirectory()) return sources(p);
    return p.endsWith(".tsx") && !/\.test\.tsx$/.test(p) ? [p] : [];
  });
}

describe("help header guard", () => {
  const withHeader = sources(SRC)
    .map((p) => ({ rel: relative(SRC, p).split(sep).join("/"), text: readFileSync(p, "utf8") }))
    .filter((f) => f.text.includes("<PageHeader"));

  it("every_page_header_passes_help", () => {
    expect(withHeader.length).toBeGreaterThan(5);
    for (const f of withHeader) {
      if (NO_HELP_HEADER.includes(f.rel)) continue;
      const uses = f.text.split("<PageHeader").length - 1;
      const helps = (f.text.match(/\bhelp=/g) ?? []).length;
      expect(helps, `${f.rel} renders <PageHeader> without help`).toBeGreaterThanOrEqual(uses);
    }
  });

  it("the_exemptions_really_render_a_header_without_help", () => {
    for (const rel of NO_HELP_HEADER) {
      const f = withHeader.find((x) => x.rel === rel);
      expect(f, `${rel} no longer renders a PageHeader: drop it from the list`).toBeDefined();
      expect(f?.text.includes("help="), `${rel} passes help: drop it from the list`).toBe(false);
    }
  });
});
