import { QueryClientProvider } from "@tanstack/react-query";
import { render, screen } from "@testing-library/react";
import { MemoryRouter, Route, Routes } from "react-router";
import { beforeEach, describe, expect, it } from "vitest";

import { AuthProvider, TOKEN_KEY } from "../api/auth";
import { makeQueryClient } from "../app/App";
import { json, mockFetch, on } from "../test/harness";
import { ActorName } from "./ActorName";

const ID = "0f3c9a7e-55aa-4b1e-9d1c-123456789abc";

beforeEach(() => {
  sessionStorage.setItem(TOKEN_KEY, "tok");
});

function show(members: Response | Promise<Response>) {
  mockFetch(on("GET", "/api/sites/s1/members", () => members as Response));
  const client = makeQueryClient();
  client.setDefaultOptions({ queries: { retry: false } });
  return render(
    <MemoryRouter initialEntries={["/sites/s1"]}>
      <QueryClientProvider client={client}>
        <AuthProvider>
          <Routes>
            <Route path="/sites/:site" element={<p data-testid="out"><ActorName id={ID} /></p>} />
          </Routes>
        </AuthProvider>
      </QueryClientProvider>
    </MemoryRouter>,
  );
}

describe("ActorName", () => {
  it("renders_nothing_while_members_load", () => {
    show(new Promise<Response>(() => {}));
    expect(screen.getByTestId("out").textContent).toBe("");
  });

  it("renders_the_name_when_known_without_the_id", async () => {
    show(json(200, [{ actor: ID, name: "Alice Ng", roles: [] }]));
    expect(await screen.findByText("Alice Ng")).toBeInTheDocument();
    expect(screen.getByTestId("out").innerHTML).not.toContain(ID);
    expect(screen.getByText("Alice Ng")).not.toHaveAttribute("title");
  });

  it("renders_someone_when_unknown_never_the_id", async () => {
    show(json(200, []));
    expect(await screen.findByText("Someone")).toBeInTheDocument();
    expect(screen.getByTestId("out").innerHTML).not.toContain(ID);
    expect(screen.getByText("Someone")).not.toHaveAttribute("title");
  });
});
