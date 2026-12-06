import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { MemoryRouter, Route, Routes } from "react-router";
import { describe, expect, it } from "vitest";

import { json, mockFetch, on } from "../test/harness";

import type { Decision } from "../api/events";
import type { PermitView, SpaceView } from "../api/queries";
import { copy } from "../copy";
import { answerFor } from "../help/articles";
import type { PhraseContext } from "../outcome/phrases";
import { AnswerPanel } from "./AnswerPanel";

const space = { id: "L2-plant", name: "Level 2 plant room" } as SpaceView;

const hz = (tag: string) => ({
  code: `hazard:${tag}`,
  source: "core",
  message: `server says ${tag}`,
  related: ["permit:GAS-1"],
});

const gas = {
  id: "GAS-1",
  work_type: "core/gas-line-work",
  holder: "alice",
  window: { start: "2026-11-20T08:00:00Z", end: "2026-11-21T10:00:00Z" },
} as unknown as PermitView;

const phrases: PhraseContext = {
  permits: new Map([["GAS-1", gas]]),
  workTypes: new Map([["core/gas-line-work", "Gas-line work"]]),
  areas: new Map(),
};

const dec = (over: Partial<Decision>): Decision =>
  ({
    verdict: "red",
    reasons: [hz("flammable-atmosphere"), hz("ignition"), hz("sparks")],
    controls: [],
    evaluated_at: "2026-11-20T10:00:00Z",
    ...over,
  }) as unknown as Decision;

function show(props: Partial<Parameters<typeof AnswerPanel>[0]> = {}) {
  return render(
    <QueryClientProvider client={new QueryClient({ defaultOptions: { queries: { retry: false } } })}>
      <MemoryRouter initialEntries={["/sites/demo/map"]}>
        <Routes>
          <Route
            path="/sites/:site/map"
            element={
              <AnswerPanel
                decision={dec({})}
                space={space}
                levelName="Level 2"
                current
                picked={false}
                phrases={phrases}
                {...props}
              />
            }
          />
        </Routes>
      </MemoryRouter>
    </QueryClientProvider>,
  );
}

describe("AnswerPanel", () => {
  it("red_answer_with_grouped_reason_and_details", async () => {
    show();
    expect(screen.getByText("Level 2")).toBeInTheDocument();
    expect(screen.getByRole("heading", { level: 2, name: "Level 2 plant room" })).toBeInTheDocument();
    expect(screen.getByText("No, not right now")).toBeInTheDocument();
    expect(screen.getAllByText(/is under way here/)).toHaveLength(1);
    expect(screen.getByText("3 reasons")).toBeInTheDocument();
    await userEvent.click(screen.getByText("Details"));
    for (const t of ["flammable-atmosphere", "ignition", "sparks"]) {
      expect(screen.getByText(`server says ${t}`)).toBeVisible();
    }
    expect(screen.getByText(/Answered by the Permo server at/)).toBeInTheDocument();
  });

  it("reason_line_why_opens_its_family_answer_with_the_line_first", async () => {
    mockFetch();
    show();
    await userEvent.click(screen.getByRole("button", { name: copy.help.why }));
    const sheet = await screen.findByRole("dialog");
    const facts = within(sheet).getByRole("list", { name: copy.help.facts });
    expect(within(facts).getByText(/is under way here/)).toBeInTheDocument();
    for (const t of ["flammable-atmosphere", "ignition", "sparks"]) {
      expect(within(facts).getByText(`server says ${t}`)).toBeInTheDocument();
    }
    expect(within(sheet).getByRole("heading", { name: answerFor("hazard").title })).toBeInTheDocument();
  });

  it("picked_time_red_wording", () => {
    show({ picked: true });
    expect(screen.getByText("No, not at that time")).toBeInTheDocument();
  });

  it("green_and_conditional_wording", () => {
    const { unmount } = show({ decision: dec({ verdict: "green", reasons: [] }) });
    expect(screen.getByText("Yes")).toBeInTheDocument();
    unmount();
    show({
      decision: dec({
        verdict: "conditional",
        reasons: [],
        controls: [{ kind: "fire-watch", params: {} }],
      } as Partial<Decision>),
    });
    expect(screen.getByText("Yes, with controls")).toBeInTheDocument();
    expect(screen.getByText("fire watch")).toBeInTheDocument();
  });

  it("not_current_shows_grey_and_note", () => {
    const { container } = show({ current: false, notCurrentText: "Stale, do not rely." });
    expect(screen.getByText("Not current")).toBeInTheDocument();
    expect(screen.getByText("Stale, do not rely.")).toBeInTheDocument();
    expect(container.querySelector(".answer__verdict--unknown")).not.toBeNull();
    for (const c of ["red", "conditional", "green"]) {
      expect(container.querySelector(`[class*="--${c}"]`)).toBeNull();
    }
  });

  it("not_current_hides_reasons_cards_and_controls_behind_a_closed_disclosure", async () => {
    const { container } = show({
      current: false,
      decision: dec({ controls: [{ kind: "fire-watch", params: {} }] } as Partial<Decision>),
    });
    expect(screen.getByText("Not current")).toBeInTheDocument();
    const disclosure = container.querySelector(".answer__last");
    expect(disclosure).not.toBeNull();
    expect(disclosure).toHaveAttribute("data-state", "closed");
    expect(within(disclosure as HTMLElement).getByText("Last known reasons (not current)")).toBeInTheDocument();
    // Everything the server last said is inside it; nothing outside.
    const outside = (text: RegExp | string) =>
      screen.queryAllByText(text).filter((el) => !(disclosure as HTMLElement).contains(el));
    expect(outside(/is under way here/)).toHaveLength(0);
    expect(outside("Permits involved")).toHaveLength(0);
    expect(outside("Needed controls")).toHaveLength(0);
    expect(outside(/Answered by the Permo server/)).toHaveLength(0);
    expect(screen.queryByText("The server gave no reasons.")).toBeNull();
    await userEvent.click(screen.getByText("Last known reasons (not current)"));
    expect(within(disclosure as HTMLElement).getByText("Needed controls")).toBeVisible();
  });

  it("current_answer_has_no_last_known_disclosure", () => {
    const { container } = show();
    expect(container.querySelector(".answer__last")).toBeNull();
  });

  it("verdict_alone_is_live_region", () => {
    const { container } = show();
    const live = container.querySelectorAll("[aria-live]");
    expect(live).toHaveLength(1);
    expect(within(live[0] as HTMLElement).getByText("No, not right now")).toBeInTheDocument();
  });

  it("permit_card_links_and_names", async () => {
    show();
    const link = screen.getByRole("link", { name: /GAS-1/ });
    expect(link).toHaveAttribute("href", "/sites/demo/permits/GAS-1");
    expect(link.textContent).toContain("Gas-line work");
    expect(screen.getByText(/Planned to end/)).toBeInTheDocument();
    expect(await screen.findByText(/holds it/)).toBeInTheDocument();
  });

  it("holder_line_waits_for_members", () => {
    show();
    expect(screen.queryByText(/holds it/)).toBeNull();
  });

  it("unknown_permit_still_linked_by_id", () => {
    show({ phrases: { ...phrases, permits: new Map() } });
    expect(screen.getByRole("link", { name: /GAS-1/ })).toHaveAttribute("href", "/sites/demo/permits/GAS-1");
  });

  it("holder_shown_by_name_never_raw_id", async () => {
    mockFetch(on("GET", "/api/sites/demo/members", () => json(200, [{ actor: "alice", name: "Alice Ng", roles: [] }])));
    show();
    expect(await screen.findByText(/Alice Ng holds it/)).toBeInTheDocument();
    expect(screen.queryByText(/alice holds/)).toBeNull();
  });

  it("unknown_holder_is_someone", async () => {
    mockFetch(on("GET", "/api/sites/demo/members", () => json(200, [])));
    show();
    expect(await screen.findByText(/Someone holds it/)).toBeInTheDocument();
    expect(screen.queryByText(/alice/)).toBeNull();
  });
});
