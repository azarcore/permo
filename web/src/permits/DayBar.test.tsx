import { render } from "@testing-library/react";
import { describe, expect, it } from "vitest";

import { DayBar } from "./DayBar";

const at = (day: number, h: number, m = 0) => new Date(2026, 10, day, h, m).toISOString();
const ticks = (c: HTMLElement) => [...c.querySelectorAll(".daybar__tick")].map((t) => t.textContent);

describe("DayBar", () => {
  it("long_window_has_separate_start_and_end_ticks", () => {
    const { container } = render(<DayBar start={at(23, 8)} end={at(23, 17)} />);
    expect(ticks(container)).toEqual(["08:00", "17:00"]);
  });

  it("short_window_shares_one_label", () => {
    const { container } = render(<DayBar start={at(23, 9)} end={at(23, 10)} />);
    expect(ticks(container)).toEqual(["09:00–10:00"]);
  });

  it("midnight_crossing_window_never_prints_labels_over_each_other", () => {
    const { container } = render(<DayBar start={at(23, 20, 24)} end={at(24, 0, 24)} />);
    expect(container.querySelector(".daybar")?.getAttribute("data-days")).toBe("2");
    expect(ticks(container)).toEqual(["20:24–00:24"]);
  });
});
