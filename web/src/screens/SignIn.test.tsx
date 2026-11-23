import { act, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it } from "vitest";

import { TOKEN_KEY } from "../api/auth";
import { json, mockFetch, on, renderApp, type Route } from "../test/harness";

const PASSWORD = "correct horse battery staple";

/** A signed-in member of one site, `s1`, as site-admin. */
const memberOfS1: Route[] = [
  on("GET", "/api/whoami", () => json(200, { actor: "actor-1", account: "acc-1" })),
  on("GET", "/api/sites", () => json(200, [{ site: "s1", roles_of_caller: ["site-admin"] }])),
  on("GET", "/api/sites/s1", () =>
    json(200, { site: "s1", seq: 7, packs: [], roles_of_caller: ["site-admin"] }),
  ),
];

async function submitSignIn(username: string, password: string) {
  const user = userEvent.setup();
  await user.type(await screen.findByLabelText("Username"), username);
  await user.type(screen.getByLabelText("Password"), password);
  await user.click(screen.getByRole("button", { name: "Sign in" }));
  return user;
}

describe("sign in", () => {
  it("sign_in_stores_token_in_session_storage_only", async () => {
    const { seen } = mockFetch(
      on("POST", "/api/auth/token", () => json(201, { token_id: "tid-1", token: "tok-secret" })),
      ...memberOfS1,
    );
    renderApp("/sites/s1/permits");

    // Unauthenticated: sent to sign-in, then back to the same route.
    await submitSignIn("ana", PASSWORD);
    expect(await screen.findByRole("heading", { name: "Permits" })).toBeInTheDocument();

    expect(sessionStorage.getItem(TOKEN_KEY)).toBe("tok-secret");
    expect(localStorage.length).toBe(0);
    for (let i = 0; i < sessionStorage.length; i++) {
      const key = sessionStorage.key(i) ?? "";
      expect(sessionStorage.getItem(key)).not.toContain(PASSWORD);
    }

    const tokenReq = seen.find((r) => r.url === "/api/auth/token");
    expect(tokenReq?.body).toMatchObject({ username: "ana", password: PASSWORD });
    for (const r of seen) expect(r.url).not.toContain(encodeURIComponent(PASSWORD).slice(0, 8));
    // Later calls carry the token as a bearer.
    const siteReq = seen.find((r) => r.url === "/api/sites/s1");
    expect(siteReq?.headers.get("Authorization")).toBe("Bearer tok-secret");
  });

  it("sign_in_shows_invalid_credentials_and_clears_password", async () => {
    mockFetch(
      on("POST", "/api/auth/token", () =>
        json(401, { error: "invalid_credentials", message: "invalid username or password" }),
      ),
    );
    renderApp("/sign-in");
    await submitSignIn("ana", "wrong");
    expect(await screen.findByRole("alert")).toHaveTextContent("Wrong username or password.");
    expect(screen.getByLabelText("Password")).toHaveValue("");
    expect(sessionStorage.getItem(TOKEN_KEY)).toBeNull();
  });

  it("sign_in_shows_too_many_attempts_with_wait", async () => {
    mockFetch(
      on("POST", "/api/auth/token", () =>
        json(
          429,
          { error: "too_many_attempts", message: "too many failed attempts; retry later" },
          { "Retry-After": "120" },
        ),
      ),
    );
    renderApp("/sign-in");
    await submitSignIn("ana", PASSWORD);
    const alert = await screen.findByRole("alert");
    expect(alert).toHaveTextContent("Too many failed attempts. Wait 2 minutes, then try again.");
    expect(screen.getByLabelText("Password")).toHaveValue("");
  });

  it("sign_out_clears_token_and_calls_server", async () => {
    sessionStorage.setItem(TOKEN_KEY, "tok-live");
    const { seen } = mockFetch(
      on("POST", "/api/auth/sign-out", () => json(204, null)),
      ...memberOfS1,
    );
    renderApp("/sites/s1/map");

    const user = userEvent.setup();
    await user.click(await screen.findByRole("button", { name: "Account" }));
    await user.click(screen.getByRole("button", { name: "Sign out" }));

    expect(await screen.findByRole("heading", { name: "Sign in" })).toBeInTheDocument();
    expect(screen.getByRole("status")).toHaveTextContent("You have signed out.");
    const signOut = seen.find((r) => r.url === "/api/auth/sign-out");
    expect(signOut?.method).toBe("POST");
    expect(signOut?.headers.get("Authorization")).toBe("Bearer tok-live");
    expect(sessionStorage.getItem(TOKEN_KEY)).toBeNull();
  });

  it("unauthorized_elsewhere_returns_to_sign_in_then_same_route", async () => {
    sessionStorage.setItem(TOKEN_KEY, "tok-revoked");
    let revoked = true;
    mockFetch(
      (req) =>
        revoked && req.url !== "/api/auth/token"
          ? json(401, { error: "unauthorized", message: "missing or invalid API token" })
          : undefined,
      on("POST", "/api/auth/token", () => {
        revoked = false;
        return json(201, { token_id: "tid-2", token: "tok-new" });
      }),
      ...memberOfS1,
    );
    renderApp("/sites/s1/check");

    expect(await screen.findByRole("status")).toHaveTextContent(
      "You were signed out. Sign in again to continue.",
    );
    expect(sessionStorage.getItem(TOKEN_KEY)).toBeNull();
    await submitSignIn("ana", PASSWORD);
    expect(await screen.findByRole("heading", { name: "Check here" })).toBeInTheDocument();
  });

  it("stale_401_after_new_sign_in_keeps_session", async () => {
    sessionStorage.setItem(TOKEN_KEY, "tok-old");
    // The old session's whoami is held until after the user has signed out
    // and in again, then answers 401 for that (now revoked) token.
    let releaseOld: (res: Response) => void = () => undefined;
    const oldWhoami = new Promise<Response>((resolve) => {
      releaseOld = resolve;
    });
    mockFetch(
      (req) =>
        req.url === "/api/whoami" && req.headers.get("Authorization") === "Bearer tok-old"
          ? oldWhoami
          : undefined,
      on("POST", "/api/auth/sign-out", () => json(204, null)),
      on("POST", "/api/auth/token", () => json(201, { token_id: "tid-new", token: "tok-new" })),
      ...memberOfS1,
    );
    renderApp("/sites/s1/map");

    const user = userEvent.setup();
    await user.click(await screen.findByRole("button", { name: "Account" }));
    await user.click(screen.getByRole("button", { name: "Sign out" }));
    await submitSignIn("ana", PASSWORD);
    expect(await screen.findByRole("heading", { name: "Map" })).toBeInTheDocument();
    expect(sessionStorage.getItem(TOKEN_KEY)).toBe("tok-new");

    releaseOld(json(401, { error: "unauthorized", message: "missing or invalid API token" }));
    await oldWhoami;
    // The map screen's own requests settle meanwhile: inside act.
    await act(() => new Promise((r) => setTimeout(r, 20)));

    expect(sessionStorage.getItem(TOKEN_KEY)).toBe("tok-new");
    expect(screen.getByRole("heading", { name: "Map" })).toBeInTheDocument();
    expect(screen.queryByRole("heading", { name: "Sign in" })).toBeNull();
  });

  it("shell_shows_overrides_only_for_allowed_roles", async () => {
    sessionStorage.setItem(TOKEN_KEY, "tok");
    mockFetch(
      on("GET", "/api/sites/s1", () =>
        json(200, { site: "s1", seq: 1, packs: [], roles_of_caller: ["requester"] }),
      ),
      ...memberOfS1,
    );
    renderApp("/sites/s1/map");
    const nav = await screen.findByRole("navigation", { name: "Site sections" });
    expect(await within(nav).findByRole("link", { name: "Permits" })).toBeInTheDocument();
    expect(within(nav).queryByRole("link", { name: "Overrides" })).toBeNull();
    // Live only once the stream is open and the site data re-fetched.
    expect(await screen.findByText("Live")).toBeInTheDocument();
  });
});
