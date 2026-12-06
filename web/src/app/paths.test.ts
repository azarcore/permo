import { describe, expect, it } from "vitest";

import { mapSpacePath, paths, safeNext } from "./paths";

const ORIGIN = "https://permo.example";

describe("safeNext", () => {
  it("safe_next_rejects_cross_origin", () => {
    for (const bad of [
      "//x",
      "//evil.com/sites",
      "/\\x",
      "/\\\\evil.com",
      "/\t/x",
      "/\n/x",
      "/\r/x",
      "/\u007f/x",
      "https://x",
      "javascript:alert(1)",
      "/sign-in?next=/sites/demo/map",
      "/sign-in",
      "",
      "sites/demo",
    ]) {
      expect(safeNext(bad, ORIGIN), JSON.stringify(bad)).toBe("/");
    }
    expect(safeNext(null, ORIGIN)).toBe("/");
  });

  it("safe_next_keeps_same_app_paths", () => {
    expect(safeNext("/sites/demo/map?x=1#y", ORIGIN)).toBe("/sites/demo/map?x=1#y");
    expect(safeNext("/sites/a%20b/permits", ORIGIN)).toBe("/sites/a%20b/permits");
  });

  it("areas_path_is_per_site_and_encoded", () => {
    expect(paths.areas("demo")).toBe("/sites/demo/areas");
    expect(paths.areas("a b")).toBe("/sites/a%20b/areas");
    expect(safeNext("/sites/demo/areas", ORIGIN)).toBe("/sites/demo/areas");
  });

  it("people_path_is_per_site_and_encoded", () => {
    expect(paths.people("demo")).toBe("/sites/demo/people");
    expect(paths.people("a b")).toBe("/sites/a%20b/people");
  });

  it("gas_path_is_per_site_and_encoded", () => {
    expect(paths.gas("demo")).toBe("/sites/demo/gas");
    expect(paths.gas("a b")).toBe("/sites/a%20b/gas");
  });
});

describe("paths", () => {
  it("overview_is_the_site_home_and_map_space_keeps_the_question", () => {
    expect(paths.overview("demo")).toBe("/sites/demo");
    expect(paths.overview("a b")).toBe("/sites/a%20b");
    expect(mapSpacePath("demo", "L2-plant")).toBe("/sites/demo/map?space=L2-plant");
    expect(mapSpacePath("demo", "a&b", new URLSearchParams("work=core%2Fhot-work&space=old"))).toBe(
      "/sites/demo/map?work=core%2Fhot-work&space=a%26b",
    );
  });
});

describe("help paths", () => {
  it("builds_site_scoped_help_urls", () => {
    expect(paths.help("s1")).toBe("/sites/s1/help");
    expect(paths.helpArticle("s1", "unsafe-floor")).toBe("/sites/s1/help/unsafe-floor");
    expect(paths.helpArticle("a b", "x/y")).toBe("/sites/a%20b/help/x%2Fy");
  });
});
