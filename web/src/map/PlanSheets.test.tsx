import { readFileSync } from "node:fs";
import { resolve } from "node:path";

import { cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";

import type { AreaView, PermitView, SpaceView, Verdict } from "../api/queries";
import { PlanSheets } from "./PlanSheets";
import { box, spaces } from "./planFixture";
import type { MapViewProps } from "./view";

const verdicts = new Map<string, Verdict>([
  ["L1-plant", "green"],
  ["L2-plant", "red"],
  ["L2-office", "green"],
  ["L2-desk", "conditional"],
  ["L3-roof", "green"],
  ["L3-riser", "green"],
  ["yard", "red"],
]);

const gas = { id: "GAS-1", volume: box(24, 3, 5, 28, 6, 7) } as unknown as PermitView;

function props(extra: Partial<MapViewProps> = {}): MapViewProps {
  return {
    spaces,
    level: null,
    verdicts,
    current: true,
    selected: null,
    onSelect: () => {},
    permits: [],
    areas: [],
    ...extra,
  };
}

const sheetNames = () => screen.getAllByRole("group").map((g) => g.getAttribute("aria-label"));

describe("PlanSheets", () => {
  it("renders_one_sheet_per_level_with_datums", () => {
    render(<PlanSheets {...props()} />);
    expect(sheetNames()).toEqual(["Level 3 plan", "Level 2 plan", "Level 1 plan", "Other plan"]);
    expect(screen.getByText("+8.00 m")).toBeTruthy();
    expect(screen.getByText("+4.00 m")).toBeTruthy();
    expect(screen.getByText("±0.00 m")).toBeTruthy();
    expect(screen.getByRole("button", { name: "Level 2 desk area, Allowed with controls" })).toBeTruthy();
    expect(screen.getByRole("button", { name: "Level 2 plant room, Not allowed" }).getAttribute("class")).toContain(
      "room--red",
    );
  });

  it("room_click_and_keys_select", async () => {
    const onSelect = vi.fn();
    render(<PlanSheets {...props({ onSelect, selected: "L3-roof" })} />);
    const user = userEvent.setup();
    const roof = screen.getByRole("button", { name: /^Roof access/ });
    expect(roof.getAttribute("aria-pressed")).toBe("true");
    await user.click(roof);
    expect(onSelect).toHaveBeenLastCalledWith("L3-roof");
    roof.focus();
    await user.keyboard("{ArrowDown}");
    // List order: L1 sheet's rooms follow the model order of levels.
    const next = document.activeElement;
    expect(next?.getAttribute("aria-label")).toMatch(/^Riser/);
    await user.keyboard("{Enter}");
    expect(onSelect).toHaveBeenLastCalledWith("L3-riser");
    await user.keyboard("{End}");
    expect(document.activeElement?.getAttribute("aria-label")).toMatch(/^Gas yard/);
    await user.keyboard("{Home}");
    expect(document.activeElement?.getAttribute("aria-label")).toMatch(/^Level 1 plant room/);
    await user.keyboard(" ");
    expect(onSelect).toHaveBeenLastCalledWith("L1-plant");
  });

  it("not_current_greys_every_room", () => {
    render(<PlanSheets {...props({ current: false })} />);
    const rooms = [...document.querySelectorAll("g[role=button]")];
    expect(rooms.length).toBe(6);
    for (const r of rooms) {
      expect(r.getAttribute("class")).toContain("room--unknown");
      expect(r.getAttribute("aria-label")).toMatch(/Not current$/);
    }
  });

  it("plan_room_without_decision_is_not_current", () => {
    const partial = new Map(verdicts);
    partial.delete("L2-desk");
    render(<PlanSheets {...props({ verdicts: partial })} />);
    const office = screen.getByRole("button", { name: /^Level 2 desk area/ });
    expect(office.getAttribute("class")).toContain("room--unknown");
    expect(office.getAttribute("aria-label")).toMatch(/Not current$/);
  });

  it("tiny_room_keeps_accessible_name", () => {
    const tiny: SpaceView[] = spaces.filter((s) => s.id === "L3" || s.id === "L3-riser");
    const { container } = render(<PlanSheets {...props({ spaces: tiny })} />);
    expect(container.querySelector("text")).toBeNull();
    expect(screen.getByRole("button", { name: "Riser, Allowed" })).toBeTruthy();
  });

  it("big_room_shows_name_and_verdict_words", () => {
    const v = new Map(verdicts).set("L1-plant", "conditional");
    const { container } = render(<PlanSheets {...props({ verdicts: v })} />);
    // The printed words sit beside the room buttons (so a button's name is
    // its own), over the room.
    screen.getByRole("button", { name: /^Level 1 plant room/ });
    expect(screen.getAllByText("Level 1 plant room").length).toBeGreaterThan(0);
    expect(screen.getByText("! With controls")).toBeTruthy();
    expect(container.querySelectorAll("svg pattern").length).toBeGreaterThan(0);
  });

  it("permit_drawn_on_overlapping_levels_only", () => {
    const area = { area: "AREA-9", volume: box(1, 1, 3.2, 3, 3, 3.8) } as unknown as AreaView;
    render(<PlanSheets {...props({ permits: [gas], areas: [area] })} />);
    const l2 = screen.getByRole("group", { name: "Level 2 plan" });
    expect(within(l2).getByText("GAS-1")).toBeTruthy();
    expect(screen.getAllByText("GAS-1").length).toBe(1);
    const l1 = screen.getByRole("group", { name: "Level 1 plan" });
    expect(within(l1).getByText("AREA-9")).toBeTruthy();
    expect(screen.getAllByText("AREA-9").length).toBe(1);
    expect(l2.querySelector(".plan__volume")).not.toBeNull();
    expect(l1.querySelector(".plan__area")).not.toBeNull();
  });

  it("level_filter_shows_one_sheet", () => {
    render(<PlanSheets {...props({ level: "L2" })} />);
    expect(sheetNames()).toEqual(["Level 2 plan"]);
    expect(document.querySelectorAll("g[role=button]").length).toBe(2);
  });

  it("room_click_selects", () => {
    const onSelect = vi.fn();
    render(<PlanSheets {...props({ onSelect })} />);
    fireEvent.click(screen.getByRole("button", { name: /^Level 2 desk area/ }));
    expect(onSelect).toHaveBeenCalledWith("L2-desk");
  });

  it("volume_touching_boundary_not_on_neighbour_sheets", () => {
    const slab = { id: "SLAB", volume: box(1, 1, 4, 3, 3, 8) } as unknown as PermitView;
    render(<PlanSheets {...props({ permits: [slab] })} />);
    expect(within(screen.getByRole("group", { name: "Level 2 plan" })).getByText("SLAB")).toBeTruthy();
    expect(screen.getAllByText("SLAB").length).toBe(1);
  });

  it("level_title_selects_and_shows_chip", async () => {
    const onSelect = vi.fn();
    render(<PlanSheets {...props({ onSelect, selected: "L2", verdicts: new Map([...verdicts, ["L2", "conditional"]]) })} />);
    const title = screen.getByRole("button", { name: "Level 2" });
    expect(title.getAttribute("aria-pressed")).toBe("true");
    await userEvent.setup().click(title);
    expect(onSelect).toHaveBeenCalledWith("L2");
    expect(screen.getAllByText("Allowed with controls").length).toBeGreaterThan(0);
    // Level 1 has no decision: grey chip.
    expect(document.querySelectorAll(".plan__chip.room--unknown").length).toBe(2);
  });

  it("level_chip_grey_when_not_current", () => {
    render(<PlanSheets {...props({ current: false, verdicts: new Map([["L2", "green"]]) })} />);
    expect(document.querySelectorAll(".plan__chip.room--unknown").length).toBe(3);
    expect(document.querySelectorAll(".plan__chip.room--green").length).toBe(0);
  });

  it("permit_overlay_is_outline_only_and_room_below_stays_clickable", () => {
    const onSelect = vi.fn();
    render(<PlanSheets {...props({ permits: [gas], onSelect })} />);
    const overlay = document.querySelector(".plan__volume") as Element;
    for (const shape of overlay.querySelectorAll(".plan__outline")) {
      expect(shape.getAttribute("fill")).toBe("none");
    }
    // The layer ignores the pointer (the CSS rule says so too).
    const css = readFileSync(resolve(__dirname, "../theme.css"), "utf8");
    expect(css).toMatch(/\.plan__volume,\s*\.plan__area,\s*\.plan__id\s*\{\s*pointer-events: none/);
    fireEvent.click(screen.getByRole("button", { name: /^Level 2 plant room\b/ }));
    expect(onSelect).toHaveBeenCalledWith("L2-plant");
  });

  it("selected_room_has_selection_class_and_outline", () => {
    render(<PlanSheets {...props({ selected: "L2-plant" })} />);
    const room = screen.getByRole("button", { name: /^Level 2 plant room\b/ });
    expect(room.getAttribute("class")).toContain("room--selected");
    expect(document.querySelectorAll(".plan__selection")).toHaveLength(1);
    const other = screen.getByRole("button", { name: /^Level 2 desk area\b/ });
    expect(other.getAttribute("class")).not.toContain("room--selected");
  });

  it("spanning_container_not_drawn_on_plans", () => {
    const building = {
      id: "bldg",
      name: "Building",
      parent: null,
      level: false,
      tags: [],
      shape: box(0, 0, 0, 60, 30, 12),
    } as unknown as SpaceView;
    render(<PlanSheets {...props({ spaces: [...spaces, building] })} />);
    // Not drawn: no room button, and the "Other" sheet still holds only the yard.
    expect(screen.queryByRole("button", { name: /^Building/ })).toBeNull();
    expect(sheetNames()).toContain("Other plan");
    // With nothing else on no level, the "Other" sheet is left out.
    cleanup();
    const noYard = spaces.filter((s) => s.id !== "yard");
    render(<PlanSheets {...props({ spaces: [...noYard, building] })} />);
    expect(sheetNames()).toEqual(["Level 3 plan", "Level 2 plan", "Level 1 plan"]);
    expect(screen.queryByRole("button", { name: /^Building/ })).toBeNull();
  });

  it("other_sheet_range_ignores_the_spanning_rooms_filtered_out", () => {
    const building = {
      id: "bldg",
      name: "Building",
      parent: null,
      level: false,
      tags: [],
      shape: box(0, 0, 0, 60, 30, 12),
    } as unknown as SpaceView;
    // Above the yard (z 0 to 3): only the building's range reached it.
    const high = { id: "HIGH-1", volume: box(72, 2, 8, 76, 6, 10) } as unknown as PermitView;
    render(<PlanSheets {...props({ spaces: [...spaces, building], permits: [high] })} />);
    expect(within(screen.getByRole("group", { name: "Other plan" })).queryByText("HIGH-1")).toBeNull();
    // It is still drawn where it is inside the yard's range.
    cleanup();
    const low = { id: "LOW-1", volume: box(72, 2, 1, 76, 6, 2) } as unknown as PermitView;
    render(<PlanSheets {...props({ spaces: [...spaces, building], permits: [low] })} />);
    expect(within(screen.getByRole("group", { name: "Other plan" })).getByText("LOW-1")).toBeTruthy();
  });

  it("container_on_level_is_outline_only", () => {
    // L2-office holds L2-desk: an outline, not a button, with no verdict label.
    const { container } = render(<PlanSheets {...props()} />);
    expect(screen.queryByRole("button", { name: /^Level 2 office/ })).toBeNull();
    expect(screen.getByRole("button", { name: /^Level 2 desk area/ })).toBeTruthy();
    const outlines = container.querySelectorAll("g.room--container");
    expect(outlines.length).toBe(1);
    expect(outlines[0]?.querySelector("[fill=none]")).not.toBeNull();
    expect(screen.queryByText("Level 2 office")).toBeNull();
  });

  it("plan_room_fills_survive_tailwind", () => {
    // Tailwind's preflight and utilities must not strip the plan's fills:
    // red rooms are cross-hatched and conditional rooms striped (an SVG
    // pattern in the fill attribute), unknown rooms dotted grey (a class).
    const v = new Map(verdicts);
    v.delete("L1-plant");
    render(<PlanSheets {...props({ verdicts: v })} />);
    const shapes = (name: RegExp) => [
      ...screen.getByRole("button", { name }).querySelectorAll(".room__shape"),
    ];
    const red = shapes(/^Level 2 plant room/);
    expect(red.length).toBeGreaterThan(0);
    for (const s of red) expect(s.getAttribute("fill")).toMatch(/^url\(#[\w-]*hatch\)$/);
    for (const s of shapes(/^Level 2 desk area/)) expect(s.getAttribute("fill")).toMatch(/^url\(#[\w-]*stripe\)$/);
    // The patterns they name exist.
    const ids = [...document.querySelectorAll("pattern")].map((p) => p.id);
    for (const s of [...red, ...shapes(/^Level 2 desk area/)]) {
      expect(ids).toContain(/^url\(#(.*)\)$/.exec(s.getAttribute("fill") ?? "")?.[1]);
    }
    const unknown = screen.getByRole("button", { name: /^Level 1 plant room/ });
    expect(unknown.getAttribute("class")).toContain("room--unknown");
    for (const s of unknown.querySelectorAll(".room__shape")) expect(s.getAttribute("fill")).toBeNull();
    // The stylesheet still draws grey rooms dotted, and keeps no utility on the shapes.
    const css = readFileSync(resolve(__dirname, "../theme.css"), "utf8");
    expect(css).toMatch(/\.room--unknown \.room__shape\s*\{[^}]*stroke-dasharray/);
    expect(css).toMatch(/\.room--green \.room__shape\s*\{[^}]*fill: var\(--ok-bg\)/);
    for (const s of document.querySelectorAll(".room__shape")) {
      expect(s.getAttribute("class")).toBe("room__shape");
    }
  });
});
