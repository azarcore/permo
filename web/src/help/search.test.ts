import { describe, expect, it } from "vitest";
import type { Article } from "./model";
import { staticHelpContext } from "./context";
import { normalise, searchArticles } from "./search";

const ctx = staticHelpContext();
function art(id: string, over: Partial<Article>): Article {
  return {
    id,
    kind: "faq",
    title: id,
    summary: "s",
    keywords: ["k"],
    audience: "everyone",
    body: [],
    ...over,
  };
}

describe("normalise", () => {
  it("lower-cases, drops apostrophes and punctuation", () => {
    expect(normalise("Can't ISSUE")).toEqual(["cant", "issue"]);
    expect(normalise("  a,  b!! ")).toEqual(["a", "b"]);
  });
});

describe("searchArticles", () => {
  it("search_handles_odd_input", () => {
    const list = [art("one", { title: "Isolation" })];
    expect(searchArticles("", list, ctx)).toEqual([]);
    expect(searchArticles("!!!", list, ctx)).toEqual([]);
    expect(() => searchArticles("a".repeat(500), list, ctx)).not.toThrow();
    expect(Array.isArray(searchArticles("a ".repeat(500), list, ctx))).toBe(true);
  });

  it("uses synonyms: lapsed finds expired", () => {
    const list = [
      art("other", { title: "Other", summary: "Nothing here" }),
      art("exp", { title: "Training expired", keywords: ["expired"] }),
    ];
    expect(searchArticles("lapsed", list, ctx)[0]?.id).toBe("exp");
  });

  it("does not turn multi-word synonyms into stop-words", () => {
    const list = [
      art("noise", { title: "Noise", body: [{ kind: "p", text: "A list of the things over there, out of the way" }] }),
      art("exp", { title: "Expired", keywords: ["expired"] }),
      art("ho", { title: "Handover", keywords: ["handover"] }),
    ];
    expect(searchArticles("lapsed", list, ctx).map((a) => a.id)).toEqual(["exp"]);
    expect(searchArticles("handover", list, ctx).map((a) => a.id)).toEqual(["ho"]);
  });

  it("reaches a group by typing its phrase", () => {
    const list = [art("ho", { title: "Handover", keywords: ["handover"] }), art("x", { title: "X" })];
    expect(searchArticles("hand over", list, ctx).map((a) => a.id)).toEqual(["ho"]);
    const exp = [art("exp", { title: "Expired" })];
    expect(searchArticles("out of date", exp, ctx).map((a) => a.id)).toEqual(["exp"]);
  });

  it("ranks a title match above a body match", () => {
    const list = [
      art("body", { title: "Other", body: [{ kind: "p", text: "about gas tests" }] }),
      art("title", { title: "Gas tests", keywords: ["x"] }),
    ];
    expect(searchArticles("gas", list, ctx).map((a) => a.id)).toEqual(["title", "body"]);
  });

  it("matches a prefix of three or more letters", () => {
    const list = [art("iso", { title: "Isolation" })];
    expect(searchArticles("iso", list, ctx).map((a) => a.id)).toEqual(["iso"]);
    expect(searchArticles("is", list, ctx)).toEqual([]);
  });

  it("reads function text through the context", () => {
    const list = [art("f", { title: "T", body: [{ kind: "p", text: (c) => `course ${c.courseName("z")}` }] })];
    expect(searchArticles("required", list, ctx).map((a) => a.id)).toEqual(["f"]);
  });
});
