import { screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it } from "vitest";

import { TOKEN_KEY } from "../api/auth";
import { json, mockFetch, on, renderApp } from "../test/harness";
import {
  OVERRIDE_HASH,
  PASSWORD,
  TICKET,
  frame,
  permitView,
  pushableStream,
  recorded,
  siteRoutes,
} from "./fixtures";

const OVERRIDE_URL = "/api/sites/s1/permits/HOT-1/override";

let current: ReturnType<typeof permitView>;

async function openDetail() {
  renderApp("/sites/s1/permits/HOT-1");
  // The permit title (an h2 beside the queue).
  await screen.findByRole("heading", { level: 2, name: /HOT-1/ });
}

beforeEach(() => {
  sessionStorage.setItem(TOKEN_KEY, "tok");
  current = permitView();
});

describe("emergency override", () => {
  it("override_only_when_can_override", async () => {
    mockFetch(...siteRoutes({ roles: ["override-authority"], permit: () => current }));
    await openDetail();
    await screen.findByRole("region", { name: "Details" });
    expect(screen.queryByRole("button", { name: "Emergency override" })).toBeNull();
  });

  it("override_button_shown_when_server_allows", async () => {
    current = permitView({ can_override: true });
    mockFetch(...siteRoutes({ roles: ["requester"], permit: () => current }));
    await openDetail();
    expect(await screen.findByRole("button", { name: "Emergency override" })).toBeInTheDocument();
  });

  it("override_validates_reason_category_duration", async () => {
    current = permitView({ can_override: true });
    const { seen } = mockFetch(...siteRoutes({ roles: ["override-authority"], permit: () => current }));
    const user = userEvent.setup();
    await openDetail();
    await user.click(await screen.findByRole("button", { name: "Emergency override" }));
    const dialog = await screen.findByRole("dialog", { name: "Emergency override" });
    const form = within(dialog);

    await user.click(form.getByRole("button", { name: "Continue to sign" }));
    expect(form.getByText("Give a reason.")).toBeInTheDocument();
    expect(form.getByText("Choose a category.")).toBeInTheDocument();
    expect(form.getByText("Enter a whole number of minutes from 1 to 120.")).toBeInTheDocument();
    expect(screen.queryByRole("dialog", { name: /Sign:/ })).toBeNull();
    // Announced: a summary alert, and focus on the first field to fix, which names its error.
    expect(form.getByRole("alert")).toHaveTextContent("Fix the fields marked below.");
    expect(form.getByLabelText("Reason")).toHaveFocus();
    expect(form.getByLabelText("Reason")).toHaveAccessibleDescription(/Give a reason\./);

    // Too long a reason, a duration over the site's maximum.
    await user.click(form.getByLabelText("Reason"));
    await user.paste("x".repeat(501));
    await user.selectOptions(form.getByLabelText("Category"), "gas-leak");
    await user.type(form.getByLabelText("Duration (minutes)"), "121");
    await user.click(form.getByRole("button", { name: "Continue to sign" }));
    expect(form.getByText("The reason may be at most 500 characters.")).toBeInTheDocument();
    expect(form.queryByText("Choose a category.")).toBeNull();
    expect(form.getByText("Enter a whole number of minutes from 1 to 120.")).toBeInTheDocument();
    expect(form.getByLabelText("Reason")).toHaveFocus();

    // A zero duration is not allowed either.
    await user.clear(form.getByLabelText("Duration (minutes)"));
    await user.type(form.getByLabelText("Duration (minutes)"), "0");
    await user.click(form.getByRole("button", { name: "Continue to sign" }));
    expect(form.getByText("Enter a whole number of minutes from 1 to 120.")).toBeInTheDocument();

    expect(screen.queryByRole("dialog", { name: /Sign:/ })).toBeNull();
    expect(seen.some((r) => r.method === "POST")).toBe(false);
  });

  it("override_is_signed_with_override_statement", async () => {
    current = permitView({ can_override: true });
    const { seen } = mockFetch(
      on("POST", OVERRIDE_URL, () =>
        json(
          201,
          recorded({
            kind: "permit_overridden",
            permit: "HOT-1",
            reason: "Gas leak: isolate the valve now",
            category: "gas-leak",
            duration_minutes: 30,
            outcome: { result: "state", state: "active_overridden" },
            signature: null,
            rechecks: [],
          }),
        ),
      ),
      ...siteRoutes({ roles: ["override-authority"], permit: () => current }),
    );
    const user = userEvent.setup();
    await openDetail();
    await user.click(await screen.findByRole("button", { name: "Emergency override" }));
    const form = within(await screen.findByRole("dialog", { name: "Emergency override" }));
    await user.type(form.getByLabelText("Reason"), "  Gas leak: isolate the valve now ");
    await user.selectOptions(form.getByLabelText("Category"), "gas-leak");
    await user.type(form.getByLabelText("Duration (minutes)"), "30");
    const before = seen.filter((r) => r.method === "GET" && r.url === "/api/sites/s1/permits/HOT-1").length;
    await user.click(form.getByRole("button", { name: "Continue to sign" }));

    // The override statement, in full, before the password.
    const sign = await screen.findByRole("dialog", { name: "Sign: emergency override" });
    expect(
      await within(sign).findByText("I declare an emergency and accept responsibility for this override."),
    ).toBeInTheDocument();
    expect(within(sign).queryByLabelText("Your password")).toBeNull();
    await user.click(within(sign).getByRole("checkbox", { name: "I have read this statement" }));
    await user.click(within(sign).getByRole("button", { name: "Continue" }));
    await user.type(await within(sign).findByLabelText("Your password"), PASSWORD);
    await user.click(within(sign).getByRole("button", { name: "Sign" }));
    await within(sign).findByText(/active under an emergency override/);

    const sent = seen.filter((r) => r.method === "POST" && r.url === OVERRIDE_URL);
    expect(sent).toHaveLength(1);
    expect(sent[0]?.body).toEqual({
      reason: "Gas leak: isolate the valve now",
      category: "gas-leak",
      duration_minutes: 30,
      signing_ticket: TICKET,
      statement_hash: OVERRIDE_HASH,
    });

    await user.click(within(sign).getByRole("button", { name: "Close" }));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    // The recorded outcome stays on the page, and the permit is re-fetched.
    expect(await screen.findByText(/active under an emergency override/)).toBeInTheDocument();
    await waitFor(() =>
      expect(
        seen.filter((r) => r.method === "GET" && r.url === "/api/sites/s1/permits/HOT-1").length,
      ).toBeGreaterThan(before),
    );
  });

  it("cancelled_signing_returns_to_the_form", async () => {
    current = permitView({ can_override: true });
    mockFetch(...siteRoutes({ roles: ["override-authority"], permit: () => current }));
    const user = userEvent.setup();
    await openDetail();
    await user.click(await screen.findByRole("button", { name: "Emergency override" }));
    const form = within(await screen.findByRole("dialog", { name: "Emergency override" }));
    await user.type(form.getByLabelText("Reason"), "Fire in the riser");
    await user.selectOptions(form.getByLabelText("Category"), "fire");
    await user.type(form.getByLabelText("Duration (minutes)"), "15");
    await user.click(form.getByRole("button", { name: "Continue to sign" }));
    const sign = await screen.findByRole("dialog", { name: "Sign: emergency override" });
    await user.click(within(sign).getByRole("button", { name: "Cancel" }));
    await waitFor(() => expect(screen.queryByRole("dialog", { name: /Sign:/ })).toBeNull());
    const again = within(screen.getByRole("dialog", { name: "Emergency override" }));
    expect(again.getByLabelText("Reason")).toHaveValue("Fire in the riser");
  });

  it("override_enabled_with_warning_when_stale", async () => {
    current = permitView({ can_override: true });
    const stream = pushableStream();
    let failing = false;
    mockFetch(
      stream.route,
      (req) =>
        failing && req.url === "/api/sites/s1/permits/HOT-1"
          ? json(500, { error: "internal", message: "boom" })
          : undefined,
      ...siteRoutes({ roles: ["override-authority"], permit: () => current }),
    );
    await openDetail();
    const button = await screen.findByRole("button", { name: "Emergency override" });
    expect(screen.queryByText(/The override stays available/)).toBeNull();
    failing = true;
    stream.push(frame(41, "permit_transitioned"));
    expect(await screen.findByText(/The override stays available/)).toBeInTheDocument();
    // An emergency path is not blocked by the client's staleness.
    expect(screen.getByRole("button", { name: "Emergency override" })).toBe(button);
    expect(button).toBeEnabled();
  });
});
