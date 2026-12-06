// The real app in demo mode: requests go to the adapter, the stream is never
// opened, writes end in the demo notice, sign-in lists the sample people.

import { screen, waitFor, within, render } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { MemoryRouter } from "react-router";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { TOKEN_KEY } from "../api/auth";
import { api, ApiError, configureApi } from "../api/client";
import { AppProviders, makeQueryClient } from "../app/App";
import { copy } from "../copy";
import { useSignedAction } from "../sign/useSignedAction";
import { json, mockFetch, on, renderApp } from "../test/harness";
import { resetDemoData } from "./adapter";
import { recordings } from "./fixture";

vi.mock("./mode", () => ({ DEMO: true }));

const READ_ONLY = "This is a demo — nothing is saved";

// The screens get no permits (the fixture's permit is only a shape for the
// adapter tests).
const screens = structuredClone(recordings);
screens.responses["*"] = { ...screens.responses["*"], "GET /api/sites/demo/permits": [] };

function serveRecordings() {
  return mockFetch(on("GET", "/demo/recordings.json", () => json(200, screens)));
}

function signedInAs(name: string) {
  sessionStorage.setItem(TOKEN_KEY, `demo:${name}`);
}

describe("demo mode", () => {
  beforeEach(() => resetDemoData());
  afterEach(() => configureApi({ getToken: () => null, onUnauthorized: () => undefined }));

  it("client_answers_from_the_recordings_not_the_network", async () => {
    const { seen } = serveRecordings();
    configureApi({ getToken: () => "demo:fiona", onUnauthorized: () => undefined });
    await expect(api.get("/api/sites/demo/model")).resolves.toMatchObject({ site: "demo" });
    let refused: unknown;
    try {
      await api.post("/api/sites/demo/permits", { permit: "X-1" });
    } catch (e) {
      refused = e;
    }
    expect(refused).toBeInstanceOf(ApiError);
    expect(refused).toMatchObject({ status: 409, code: "demo_read_only", message: READ_ONLY });
    expect(seen.map((r) => r.url)).toEqual(["/demo/recordings.json"]);
  });

  it("stream_is_never_opened_and_status_says_demo_data", async () => {
    signedInAs("fiona");
    const { seen } = serveRecordings();
    renderApp("/sites/demo/permits");
    expect(await screen.findByRole("heading", { name: "Permits" })).toBeInTheDocument();
    expect((await screen.findAllByText(copy.demo.live)).length).toBeGreaterThan(0);
    // Not "not current": the recorded data is shown as it was recorded.
    expect(document.querySelector(".live-banner")).toBeNull();
    const link = screen.getByRole("link", { name: copy.demo.bannerLink });
    expect(link).toHaveAttribute("href", "https://github.com/azarcore/permo");
    expect(screen.getByText(copy.demo.banner, { exact: false })).toBeInTheDocument();
    await new Promise((r) => setTimeout(r, 50));
    expect(seen.some((r) => r.url.includes("/stream"))).toBe(false);
    expect(seen.every((r) => r.url === "/demo/recordings.json")).toBe(true);
  });

  it("unrecorded_path_shows_clear_state", async () => {
    signedInAs("fiona");
    serveRecordings();
    renderApp("/sites/demo/permits/NOPE-9");
    expect((await screen.findAllByText(copy.demo.notRecorded)).length).toBeGreaterThan(0);
    // The permit's own panel: a clear state, not a spinner forever.
    await waitFor(() => expect(screen.queryByText(copy.permits.loadingPermit)).toBeNull());
    expect(screen.queryByText(copy.errors.notFound)).toBeNull();
  });

  it("demo_sign_in_rejects_wrong_password", async () => {
    serveRecordings();
    renderApp("/sign-in");
    const user = userEvent.setup();
    const people = await screen.findByRole("list", { name: copy.demo.peopleTitle });
    expect(within(people).getByText("fiona")).toBeInTheDocument();
    expect(within(people).getByText("alice")).toBeInTheDocument();

    const username = screen.getByLabelText("Username");
    const password = screen.getByLabelText("Password");
    await user.type(username, "fiona");
    await user.type(password, "wrong");
    await user.click(screen.getByRole("button", { name: "Sign in" }));
    expect(await screen.findByRole("alert")).toHaveTextContent(copy.signIn.invalidCredentials);

    await user.clear(username);
    await user.type(username, "nobody");
    await user.type(password, "demo");
    await user.click(screen.getByRole("button", { name: "Sign in" }));
    await waitFor(() => expect(screen.getByRole("alert")).toHaveTextContent(copy.signIn.invalidCredentials));
    expect(sessionStorage.getItem(TOKEN_KEY)).toBeNull();

    // Picking a listed person fills the form; the password is demo.
    await user.click(screen.getByRole("button", { name: copy.demo.signInAs("fiona") }));
    expect(username).toHaveValue("fiona");
    expect(password).toHaveValue("demo");
    await user.click(screen.getByRole("button", { name: "Sign in" }));
    await waitFor(() => expect(sessionStorage.getItem(TOKEN_KEY)).toBe("demo:fiona"));
  });

  it("signing_ends_in_the_demo_notice", async () => {
    signedInAs("fiona");
    serveRecordings();
    function Harness() {
      const { run, dialog } = useSignedAction("demo");
      return (
        <>
          <button
            type="button"
            onClick={() =>
              void run("approve", (sig) =>
                api.post("/api/sites/demo/permits/GAS-1/transitions", { transition: { name: "approve" }, ...sig }),
              )
            }
          >
            Start
          </button>
          {dialog}
        </>
      );
    }
    render(
      <MemoryRouter>
        <AppProviders client={makeQueryClient()}>
          <Harness />
        </AppProviders>
      </MemoryRouter>,
    );
    const user = userEvent.setup();
    await user.click(screen.getByRole("button", { name: "Start" }));
    const dialog = await screen.findByRole("dialog");
    // The statement is the recorded pack text.
    expect(await within(dialog).findByText("I approve this work.")).toBeInTheDocument();
    await user.click(within(dialog).getByRole("checkbox"));
    await user.click(within(dialog).getByRole("button", { name: copy.sign.continue }));
    await user.type(within(dialog).getByLabelText(copy.sign.password), "demo");
    await user.click(within(dialog).getByRole("button", { name: copy.sign.submit }));
    expect(await within(dialog).findByRole("alert")).toHaveTextContent(READ_ONLY);
    // Nothing to retry: the password step is gone.
    expect(within(dialog).queryByLabelText(copy.sign.password)).toBeNull();
    expect(within(dialog).queryByText(copy.sign.retryNeedsPassword)).toBeNull();
  });
});
