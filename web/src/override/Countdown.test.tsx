import { act, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { TOKEN_KEY } from "../api/auth";
import { mockFetch, renderApp } from "../test/harness";
import { Countdown, remaining } from "./Countdown";
import { permitView, siteRoutes } from "./fixtures";

const NOW = Date.parse("2026-11-23T10:00:00Z");

describe("countdown", () => {
  afterEach(() => {
    vi.useRealTimers();
  });

  it("countdown_shows_remaining_and_expired", () => {
    vi.useFakeTimers({ toFake: ["setInterval", "clearInterval", "Date"] });
    vi.setSystemTime(NOW);
    const expires = new Date(NOW + 2 * 60_000 + 5_000).toISOString();
    render(<Countdown expiresAt={expires} current />);
    expect(screen.getByRole("timer")).toHaveTextContent("Ends in 2 min 05 s");

    act(() => vi.advanceTimersByTime(65_000));
    expect(screen.getByRole("timer")).toHaveTextContent("Ends in 1 min 00 s");

    // Past the server's expiry: never shown as still running.
    act(() => vi.advanceTimersByTime(61_000));
    expect(screen.queryByText(/Ends in/)).toBeNull();
    expect(screen.getByText("Time is up. The override ends at the site's next clock check.")).toBeInTheDocument();
  });

  it("countdown_formats_hours", () => {
    expect(remaining(NOW + (60 + 5) * 60_000 + 30_000, NOW)).toBe("1 h 05 min");
    expect(remaining(NOW + 59_000, NOW)).toBe("0 min 59 s");
    expect(remaining(NOW - 1, NOW)).toBeNull();
  });

  it("countdown_warns_when_not_current", () => {
    vi.useFakeTimers({ toFake: ["setInterval", "clearInterval", "Date"] });
    vi.setSystemTime(NOW);
    render(<Countdown expiresAt={new Date(NOW + 600_000).toISOString()} current={false} />);
    expect(screen.getByText(/the override may already have ended/)).toBeInTheDocument();
  });
});

describe("permit detail override", () => {
  beforeEach(() => {
    sessionStorage.setItem(TOKEN_KEY, "tok");
  });

  it("detail_shows_countdown_while_server_reports_override", async () => {
    const expires = new Date(Date.now() + 30 * 60_000).toISOString();
    const p = permitView({
      state: "active_overridden",
      override: {
        by: "u-olga",
        reason: "Gas leak",
        category: "gas-leak",
        signed_at: new Date().toISOString(),
        expires_at: expires,
        from: "approved",
      },
    });
    mockFetch(...siteRoutes({ roles: ["requester"], permit: () => p }));
    renderApp("/sites/s1/permits/HOT-1");
    const section = await screen.findByRole("region", { name: "Emergency override" });
    expect(section).toHaveTextContent(/Ends in (29|30) min/);
  });
});
