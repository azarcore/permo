import { render, screen } from "@testing-library/react";
import { MemoryRouter, useLocation } from "react-router";
import { describe, expect, it } from "vitest";

import { TOKEN_KEY } from "../api/auth";
import { AppProviders, makeQueryClient } from "../app/App";
import { AppRoutes } from "../app/routes";
import { copy } from "../copy";
import { json, mockFetch, on, renderApp } from "../test/harness";

function LocationState() {
  return <output data-testid="state">{JSON.stringify(useLocation().state ?? null)}</output>;
}

describe("site picker", () => {
  it("site_picker_lists_sites_with_roles", async () => {
    sessionStorage.setItem(TOKEN_KEY, "tok");
    mockFetch(
      on("GET", "/api/whoami", () => json(200, { actor: "a", account: "b" })),
      on("GET", "/api/sites", () =>
        json(200, [
          { site: "north-plant", roles_of_caller: ["site-admin", "area-authority"] },
          { site: "south-yard", roles_of_caller: [] },
        ]),
      ),
    );
    renderApp("/");
    const north = await screen.findByRole("link", { name: /north-plant/ });
    expect(north).toHaveAttribute("href", "/sites/north-plant/map");
    expect(north).toHaveTextContent("site admin");
    expect(north).toHaveTextContent("area authority");
    expect(screen.getByRole("link", { name: /south-yard/ })).toHaveTextContent("Member");
    // A row shows a ring when focused from the keyboard (not only a tint).
    expect(north.className).toMatch(/focus-visible:ring-\[3px\]/);
  });

  it("site_picker_one_site_goes_straight_to_map", async () => {
    sessionStorage.setItem(TOKEN_KEY, "tok");
    mockFetch(
      on("GET", "/api/whoami", () => json(200, { actor: "a", account: "b" })),
      on("GET", "/api/sites", () => json(200, [{ site: "s1", roles_of_caller: ["requester"] }])),
      on("GET", "/api/sites/s1", () =>
        json(200, { site: "s1", seq: 1, packs: [], roles_of_caller: ["requester"] }),
      ),
    );
    renderApp("/");
    expect(await screen.findByRole("heading", { name: "Map" })).toBeInTheDocument();
  });
  it("left_site_notice_shown_once_then_cleared", async () => {
    sessionStorage.setItem(TOKEN_KEY, "tok");
    mockFetch(
      on("GET", "/api/whoami", () => json(200, { actor: "a", account: "b" })),
      on("GET", "/api/sites", () => json(200, [{ site: "s1", roles_of_caller: ["requester"] }])),
    );
    const client = makeQueryClient();
    client.setDefaultOptions({ queries: { retry: false } });
    render(
      <MemoryRouter initialEntries={[{ pathname: "/", state: { notice: "noAccess" } }]}>
        <AppProviders client={client}>
          <AppRoutes />
          <LocationState />
        </AppProviders>
      </MemoryRouter>,
    );
    // Shown, and the single site does not redirect while it is.
    expect(await screen.findByRole("alert")).toHaveTextContent(copy.sites.noAccess);
    expect(screen.getByRole("link", { name: /s1/ })).toBeInTheDocument();
    // The history entry no longer carries it: a reload would not repeat it.
    expect(screen.getByTestId("state")).toHaveTextContent("null");
  });
});
