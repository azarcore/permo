import { screen } from "@testing-library/react";
import { describe, expect, it } from "vitest";

import { TOKEN_KEY } from "../api/auth";
import { json, mockFetch, on, renderApp } from "../test/harness";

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
});
