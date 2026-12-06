import { describe, expect, it } from "vitest";
import names from "./errorNames.json";

describe("errorNames.json", () => {
  it("is a sorted array without duplicates", () => {
    const list: string[] = names;
    expect(list).toEqual([...new Set(list)].sort());
  });

  it("lists the names help must explain", () => {
    for (const n of [
      "Forbidden",
      "TrainingNotCurrent",
      "LastAdmin",
      "InvalidPack",
      "SignatureRequired",
      "StatementMismatch",
      "AtmosphereUnsafe",
    ]) {
      expect(names).toContain(n);
    }
  });
});
