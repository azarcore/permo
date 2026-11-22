import { screen, within } from "@testing-library/react";
import { beforeEach, describe, expect, it } from "vitest";

import { TOKEN_KEY } from "../api/auth";
import { json, mockFetch, on, renderApp } from "../test/harness";
import { siteRoutes } from "./fixtures";

beforeEach(() => {
  sessionStorage.setItem(TOKEN_KEY, "tok");
});

describe("overrides report", () => {
  it("overrides_report_403_message", async () => {
    mockFetch(
      on("GET", "/api/sites/s1/overrides", () => json(403, { error: "forbidden", message: "forbidden" })),
      ...siteRoutes({ roles: ["requester"] }),
    );
    renderApp("/sites/s1/overrides");
    expect(await screen.findByText("Not available for your role.")).toBeInTheDocument();
    // The nav hides the report from this role.
    expect(screen.queryByRole("link", { name: "Overrides" })).toBeNull();
  });

  it("overrides_report_lists_rows_newest_first", async () => {
    mockFetch(
      on("GET", "/api/sites/s1/overrides", () =>
        json(200, [
          {
            permit: "HOT-1",
            by: "u-olga",
            reason: "Gas leak",
            category: "gas-leak",
            signed_at: "2026-11-22T09:00:00Z",
            expires_at: "2026-11-22T09:30:00Z",
            active: false,
          },
          {
            permit: "HOT-2",
            by: "u-olga",
            reason: "Fire in the riser",
            category: "fire",
            signed_at: "2026-11-23T09:00:00Z",
            expires_at: "2026-11-23T10:30:00Z",
            active: true,
          },
        ]),
      ),
      ...siteRoutes({ roles: ["area-authority"] }),
    );
    renderApp("/sites/s1/overrides");
    const table = await screen.findByRole("table", { name: "Emergency overrides" });
    expect(screen.getByRole("link", { name: "Overrides" })).toBeInTheDocument();
    const rows = within(table).getAllByRole("row").slice(1);
    expect(rows).toHaveLength(2);
    const first = within(rows[0] as HTMLElement);
    expect(first.getByRole("link", { name: "HOT-2" })).toBeInTheDocument();
    expect(await first.findByText("Olga")).toBeInTheDocument();
    expect(first.getByText("Fire in the riser")).toBeInTheDocument();
    expect(first.getByText("In effect")).toBeInTheDocument();
    expect(within(rows[1] as HTMLElement).getByText("Ended")).toBeInTheDocument();
  });
});
