import { render, screen } from "@testing-library/react";
import { describe, expect, it } from "vitest";

import { copy } from "../copy";
import { Verdict } from "./Verdict";

describe("Verdict", () => {
  it("verdict_shows_label_and_icon_not_colour_only", () => {
    const cases = [
      ["green", copy.verdict.green],
      ["conditional", copy.verdict.conditional],
      ["red", copy.verdict.red],
    ] as const;
    const icons = new Set<string>();
    for (const [value, label] of cases) {
      const { container, unmount } = render(<Verdict value={value} current />);
      const el = container.querySelector(".verdict");
      expect(el).toHaveClass(`verdict--${value}`);
      expect(screen.getByText(label)).toBeInTheDocument();
      const icon = container.querySelector(".verdict__icon");
      expect(icon).not.toBeNull();
      expect(icon).toHaveAttribute("aria-hidden", "true");
      icons.add(icon?.textContent ?? "");
      unmount();
    }
    // Each verdict has its own icon, so colour is never the only signal.
    expect(icons.size).toBe(3);
  });

  it("verdict_not_current_is_grey", () => {
    for (const value of ["green", "conditional", "red", undefined] as const) {
      const { container, unmount } = render(<Verdict value={value} current={false} />);
      const el = container.querySelector(".verdict");
      expect(el).toHaveClass("verdict--unknown");
      expect(el).not.toHaveClass("verdict--green");
      expect(screen.getByText(copy.verdict.unknown)).toBeInTheDocument();
      expect(screen.queryByText(copy.verdict.green)).toBeNull();
      expect(screen.queryByText(copy.verdict.red)).toBeNull();
      unmount();
    }
  });

  it("unrecognised_verdict_is_unknown", () => {
    // A value this UI does not know (say from a newer server) is never guessed at.
    for (const value of ["amber", "GREEN", "", "allowed"]) {
      const { container, unmount } = render(<Verdict value={value} current />);
      expect(container.querySelector(".verdict")).toHaveClass("verdict--unknown");
      expect(screen.getByText(copy.verdict.unknown)).toBeInTheDocument();
      unmount();
    }
  });
});
