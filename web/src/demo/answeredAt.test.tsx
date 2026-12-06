// In the demo the map's answer is a recorded one, not the server's: it says
// so instead of "Answered by the Permo server".

import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { MemoryRouter, Route, Routes } from "react-router";
import { describe, expect, it, vi } from "vitest";

import type { Decision } from "../api/events";
import type { SpaceView } from "../api/queries";
import { copy } from "../copy";
import { AnswerPanel } from "../map/AnswerPanel";
import { whenShort } from "../permits/format";
import { mockFetch } from "../test/harness";

vi.mock("./mode", () => ({ DEMO: true }));

const EVALUATED = "2026-11-20T10:00:00Z";

const decision = {
  verdict: "red",
  reasons: [{ code: "conflict", source: "core/air", message: "The air is unsafe.", related: [] }],
  controls: [],
  evaluated_at: EVALUATED,
} as unknown as Decision;

describe("demo answer time", () => {
  it("map_answer_says_it_is_a_sample_answer", async () => {
    mockFetch();
    render(
      <QueryClientProvider client={new QueryClient({ defaultOptions: { queries: { retry: false } } })}>
        <MemoryRouter initialEntries={["/sites/demo/map"]}>
          <Routes>
            <Route
              path="/sites/:site/map"
              element={
                <AnswerPanel
                  decision={decision}
                  space={{ id: "room-1", name: "Room 1" } as SpaceView}
                  levelName="Level 1"
                  current
                  picked={false}
                  phrases={{ permits: new Map(), workTypes: new Map(), areas: new Map() }}
                />
              }
            />
          </Routes>
        </MemoryRouter>
      </QueryClientProvider>,
    );
    await userEvent.click(screen.getByText("Details"));
    expect(screen.getByText(copy.demo.answeredAt(whenShort(EVALUATED)))).toBeInTheDocument();
    // Reads as a label and a time, so "Today 22:33" is not mid-sentence.
    expect(copy.demo.answeredAt("Today 22:33")).toBe("Sample answer from the recorded data · Today 22:33");
    expect(screen.queryByText(/Answered by the Permo server/)).toBeNull();
  });
});
