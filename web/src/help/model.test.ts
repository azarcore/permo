import { describe, expect, it } from "vitest";
import { roleLabel } from "../copy";
import { ARTICLES, answerFor, articleById } from "./articles";
import { staticHelpContext } from "./context";
import { textOf } from "./model";

describe("help model", () => {
  it("fills a function text from the context", () => {
    const out = textOf((ctx) => ctx.courseName("hot-work"), staticHelpContext());
    expect(out.length).toBeGreaterThan(0);
    expect(out).not.toContain("undefined");
    expect(textOf("plain", staticHelpContext())).toBe("plain");
  });

  it("renders_with_generic_words_while_loading", () => {
    const ctx = staticHelpContext();
    expect(ctx.courseName("x")).toBe("the required course");
    expect(ctx.workTypeName("x")).toBe("this work type");
    expect(ctx.controlName("x")).toBe("this control");
    expect(ctx.roleName("issuer")).toBe(roleLabel("issuer"));
    expect(ctx.heldRoles.size).toBe(0);
    for (const a of ARTICLES) {
      for (const b of a.body) {
        const texts =
          b.kind === "p" || b.kind === "note"
            ? [b.text]
            : b.kind === "steps"
              ? b.items
              : b.kind === "who"
                ? b.text
                  ? [b.text]
                  : []
                : [];
        for (const t of texts) {
          const s = textOf(t, ctx);
          expect(s).not.toContain("undefined");
          expect(s.trim()).not.toBe("");
        }
      }
    }
  });

  it("has well-formed articles with unique ids and resolving links", () => {
    const ids = new Set<string>();
    for (const a of ARTICLES) {
      expect(a.title.trim()).not.toBe("");
      expect(a.summary.trim()).not.toBe("");
      expect(a.keywords.length).toBeGreaterThanOrEqual(1);
      expect(ids.has(a.id)).toBe(false);
      ids.add(a.id);
    }
    for (const a of ARTICLES) {
      for (const b of a.body) {
        if (b.kind === "links") for (const id of b.articles) expect(articleById(id)).toBeDefined();
      }
    }
  });

  it("answers an unknown key with a safe generic article", () => {
    const a = answerFor("NoSuchThing");
    expect(a.kind).toBe("faq");
    expect(a.id).toBe("generic");
  });
});
