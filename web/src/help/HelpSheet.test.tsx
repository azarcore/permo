import { render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import type { ReactNode } from "react";
import { MemoryRouter, Route, Routes, useLocation } from "react-router";
import { beforeEach, describe, expect, it, vi } from "vitest";

import { TOKEN_KEY } from "../api/auth";
import type { EventBody } from "../api/events";
import { AppProviders, makeQueryClient } from "../app/App";
import { copy } from "../copy";
import { Outcome } from "../outcome/Outcome";
import { mockFetch } from "../test/harness";
import { answerFor } from "./articles";
import { WhyLink } from "./WhyLink";

function inSite(node: ReactNode, outside?: ReactNode) {
  const client = makeQueryClient();
  client.setDefaultOptions({ queries: { retry: false } });
  return render(
    <MemoryRouter initialEntries={["/sites/s1/x"]}>
      <AppProviders client={client}>
        <Routes>
          <Route path="/sites/:site/x" element={node} />
        </Routes>
        {outside}
      </AppProviders>
    </MemoryRouter>,
  );
}

const refused = (error: string) =>
  ({
    kind: "permit_transitioned",
    permit: "HOT-1",
    transition: { name: "confirm_control" },
    outcome: { result: "error", error },
    decision: null,
    rechecks: [],
    signature: null,
    by: "u-fiona",
    now: "2026-11-23T10:00:00Z",
  }) as unknown as EventBody;

/** A phone-sized window (under 768 px). */
function phone() {
  vi.stubGlobal(
    "matchMedia",
    vi.fn((query: string) => ({
      matches: query === "(max-width: 767px)",
      media: query,
      addEventListener: () => undefined,
      removeEventListener: () => undefined,
    })),
  );
}

beforeEach(() => {
  sessionStorage.setItem(TOKEN_KEY, "tok");
  mockFetch();
});

describe("Why? links", () => {
  it("unknown_code_opens_generic_answer", async () => {
    const user = userEvent.setup();
    inSite(<Outcome event={refused("Zzz")} />);
    await user.click(screen.getByRole("button", { name: copy.help.why }));
    const sheet = await screen.findByRole("dialog");
    expect(within(sheet).getByText(answerFor("generic").title)).toBeInTheDocument();
    expect(
      within(sheet).getByText(
        "Permo refused this step. The lines above say why. A site admin can explain the rule that applies.",
      ),
    ).toBeInTheDocument();
    // The case fact the screen shows comes first.
    expect(within(sheet).getByText(copy.outcome.unknownCode("Zzz"))).toBeInTheDocument();
    expect(sheet.textContent?.toLowerCase()).not.toContain("override");
  });

  it("training_refusal_shows_the_case_lines_then_the_answer", async () => {
    const user = userEvent.setup();
    inSite(
      <Outcome
        event={refused("TrainingNotCurrent")}
        refusal={{ error: "TrainingNotCurrent", role: null, courses: ["fire-watch-cert"] }}
      />,
    );
    await user.click(screen.getByRole("button", { name: copy.help.why }));
    const sheet = await screen.findByRole("dialog");
    const hintText = String(copy.outcome.hints.TrainingNotCurrent);
    const hint = within(sheet).getByText(hintText);
    const title = within(sheet).getByRole("heading", { name: answerFor("TrainingNotCurrent").title });
    // The facts come before the answer.
    expect(hint.compareDocumentPosition(title) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
    // The training line (course) and the hint: both lines the screen shows.
    const facts = within(sheet).getByRole("list", { name: copy.help.facts });
    expect(within(facts).getAllByRole("listitem")).toHaveLength(2);
    expect(within(facts).getAllByRole("listitem")[1]).toHaveTextContent(hintText);
  });

  it("success_has_no_why_link", () => {
    inSite(<Outcome event={{ ...refused("x"), outcome: { result: "ok" } } as EventBody} />);
    expect(screen.queryByRole("button", { name: copy.help.why })).toBeNull();
  });

  it("sheet_scrolls_and_returns_focus", async () => {
    phone();
    const user = userEvent.setup();
    const facts = ["One.", "Two.", "Three.", "Four.", "Five."];
    inSite(<WhyLink site="s1" helpKey="hazard" facts={facts} />);
    const why = screen.getByRole("button", { name: copy.help.why });
    await user.click(why);
    const sheet = await screen.findByRole("dialog");
    expect(sheet).toHaveClass("overflow-y-auto");
    for (const f of facts) expect(within(sheet).getByText(f)).toBeInTheDocument();
    expect(within(sheet).getByRole("heading", { name: answerFor("hazard").title })).toBeInTheDocument();
    await user.keyboard("{Escape}");
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(why).toHaveFocus();

    // The close button closes it too, and focus comes back again.
    await user.click(why);
    const again = await screen.findByRole("dialog");
    await user.click(within(again).getByRole("button", { name: copy.help.close }));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(why).toHaveFocus();
  });

  it("open_in_help_goes_to_the_article_url", async () => {
    const user = userEvent.setup();
    function Where() {
      return <output data-testid="where">{useLocation().pathname}</output>;
    }
    inSite(<WhyLink site="s1" helpKey="hazard" facts={["One."]} />, <Where />);
    await user.click(screen.getByRole("button", { name: copy.help.why }));
    const sheet = await screen.findByRole("dialog");
    await user.click(within(sheet).getByRole("link", { name: copy.help.openInHelp }));
    expect(screen.getByTestId("where")).toHaveTextContent(`/sites/s1/help/${answerFor("hazard").id}`);
  });
});
