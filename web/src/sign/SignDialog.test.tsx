import { act, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { MemoryRouter } from "react-router";
import { describe, expect, it, vi } from "vitest";

import { TOKEN_KEY } from "../api/auth";
import { api } from "../api/client";
import type { EventBody } from "../api/events";
import { keys } from "../api/keys";
import { AppProviders, makeQueryClient } from "../app/App";
import { json, mockFetch, on, type Route, type SeenRequest } from "../test/harness";
import { useSignedAction, type SignedResult } from "./useSignedAction";

const PASSWORD = "correct horse battery staple";
const TICKET = "ticket-secret-1";
const HASH_APPROVE = "a".repeat(64);
const HASH_ISSUE = "b".repeat(64);
const APPROVE_TEXT =
  "I confirm that I have inspected the work area and that the hazards are controlled.";
const TRANSITIONS = "/api/sites/s1/permits/p1/transitions";

const approveStatement = {
  id: "approve-stmt",
  action: "approve",
  version: 3,
  text: APPROVE_TEXT,
  hash: HASH_APPROVE,
  pack: "core",
};
const statements = [
  approveStatement,
  { id: "issue-stmt", action: "issue", version: 1, text: "Issue text.", hash: HASH_ISSUE, pack: "core" },
];

function transitioned(outcome: unknown, decision: unknown = null) {
  return {
    seq: 12,
    event: {
      kind: "permit_transitioned",
      by: "actor-1",
      permit: "p1",
      transition: { name: "approve" },
      now: "2026-11-23T10:00:00Z",
      outcome,
      decision,
      rechecks: [],
      signature: null,
    },
  };
}

const base: Route[] = [
  on("GET", "/api/whoami", () => json(200, { actor: "actor-1", account: "acc-1" })),
  on("GET", "/api/sites/s1/statements", () => json(200, statements)),
];

const ticketOk = on("POST", "/api/auth/signing-ticket", () =>
  json(201, { ticket: TICKET, expires_at: "2026-11-23T10:02:00Z" }),
);

function send(sig: { signing_ticket: string; statement_hash: string }) {
  return api.post<{ seq: number; event: EventBody }>(TRANSITIONS, {
    transition: { name: "approve" },
    ...sig,
  });
}

function Harness({ action, onResult }: { action: string; onResult: (r: SignedResult) => void }) {
  const { run, dialog } = useSignedAction("s1");
  return (
    <>
      <button type="button" onClick={() => void run(action, send).then(onResult)}>
        Start
      </button>
      {dialog}
    </>
  );
}

function setup(action = "approve") {
  sessionStorage.setItem(TOKEN_KEY, "tok-1");
  const client = makeQueryClient();
  client.setDefaultOptions({ queries: { retry: false } });
  const onResult = vi.fn<(r: SignedResult) => void>();
  render(
    <MemoryRouter>
      <AppProviders client={client}>
        <Harness action={action} onResult={onResult} />
      </AppProviders>
    </MemoryRouter>,
  );
  return { user: userEvent.setup(), onResult, client };
}

async function open(user: ReturnType<typeof userEvent.setup>) {
  await user.click(screen.getByRole("button", { name: "Start" }));
  return screen.findByRole("dialog");
}

async function readAndContinue(user: ReturnType<typeof userEvent.setup>) {
  await user.click(await screen.findByRole("checkbox", { name: "I have read this statement" }));
  await user.click(screen.getByRole("button", { name: "Continue" }));
}

async function signWith(user: ReturnType<typeof userEvent.setup>, password = PASSWORD) {
  await user.type(await screen.findByLabelText("Your password"), password);
  await user.click(screen.getByRole("button", { name: "Sign" }));
}

const ticketRequests = (seen: SeenRequest[]) =>
  seen.filter((r) => r.url === "/api/auth/signing-ticket");

describe("signing dialog", () => {
  it("statement_shown_before_password", async () => {
    mockFetch(...base, ticketOk);
    const { user } = setup();
    const dialog = await open(user);
    expect(dialog).toHaveAccessibleName("Sign: approve permit");
    expect(await within(dialog).findByText(APPROVE_TEXT)).toBeInTheDocument();
    expect(within(dialog).getByText(/approve-stmt, version 3, from core/)).toBeInTheDocument();
    expect(within(dialog).queryByLabelText("Your password")).toBeNull();
  });

  it("cannot_continue_without_reading_ack", async () => {
    const { seen } = mockFetch(...base, ticketOk);
    const { user } = setup();
    await open(user);
    await screen.findByText(APPROVE_TEXT);
    const next = screen.getByRole("button", { name: "Continue" });
    expect(next).toBeDisabled();
    await user.click(next);
    expect(screen.queryByLabelText("Your password")).toBeNull();
    await user.click(screen.getByRole("checkbox", { name: "I have read this statement" }));
    expect(next).toBeEnabled();
    await user.click(next);
    expect(await screen.findByLabelText("Your password")).toBeInTheDocument();
    expect(ticketRequests(seen)).toHaveLength(0);
  });

  it("sends_hash_of_displayed_statement", async () => {
    const { seen } = mockFetch(
      ...base,
      ticketOk,
      on("POST", TRANSITIONS, () => json(201, transitioned({ result: "state", state: "approved" }))),
    );
    const { user, onResult } = setup("approve");
    await open(user);
    await screen.findByText(APPROVE_TEXT);
    await readAndContinue(user);
    await signWith(user);

    expect(await screen.findByRole("heading", { name: /The permit is now approved/ })).toBeInTheDocument();
    const cmd = seen.find((r) => r.url === TRANSITIONS);
    expect(cmd?.body).toEqual({
      transition: { name: "approve" },
      signing_ticket: TICKET,
      statement_hash: HASH_APPROVE,
    });
    await user.click(screen.getByRole("button", { name: "Close" }));
    await waitFor(() => expect(onResult).toHaveBeenCalledTimes(1));
    expect(onResult.mock.calls[0]?.[0].kind).toBe("ok");
    expect(onResult.mock.calls[0]?.[0].event?.kind).toBe("permit_transitioned");
  });

  it("statement_frozen_while_reading", async () => {
    let stmts = statements;
    const newText = "Revised: I confirm the area is isolated and tested.";
    const { seen } = mockFetch(
      on("GET", "/api/whoami", () => json(200, { actor: "actor-1", account: "acc-1" })),
      on("GET", "/api/sites/s1/statements", () => json(200, stmts)),
      ticketOk,
      on("POST", TRANSITIONS, () => json(201, transitioned({ result: "ok" }))),
    );
    const { user, client } = setup();
    await open(user);
    await screen.findByText(APPROVE_TEXT);
    const reads = () => seen.filter((r) => r.url === "/api/sites/s1/statements").length;
    const before = reads();

    // The packs change while the signer is reading: the query is refetched
    // with a new statement, but the one on screen stays.
    stmts = [{ ...approveStatement, version: 4, text: newText, hash: "c".repeat(64) }];
    await act(() => client.invalidateQueries({ queryKey: keys.statements("s1") }));
    await waitFor(() => expect(reads()).toBe(before + 1));
    await waitFor(() =>
      expect(client.getQueryData(keys.statements("s1"))).toEqual(stmts),
    );
    expect(screen.getByText(APPROVE_TEXT)).toBeInTheDocument();
    expect(screen.queryByText(newText)).toBeNull();
    expect(screen.getByText(/approve-stmt, version 3, from core/)).toBeInTheDocument();

    // Signed: the hash is the one of the text that was read.
    await readAndContinue(user);
    await signWith(user);
    expect(await screen.findByRole("heading", { name: "Done" })).toBeInTheDocument();
    const cmd = seen.find((r) => r.url === TRANSITIONS);
    expect((cmd?.body as { statement_hash: string }).statement_hash).toBe(HASH_APPROVE);
  });

  it("password_cleared_after_ticket_request", async () => {
    let answer: (r: Response) => void = () => undefined;
    const { seen } = mockFetch(
      ...base,
      (req) =>
        req.url === "/api/auth/signing-ticket"
          ? new Promise<Response>((resolve) => (answer = resolve))
          : undefined,
      on("POST", TRANSITIONS, () => json(201, transitioned({ result: "ok" }))),
    );
    const { user } = setup();
    await open(user);
    await screen.findByText(APPROVE_TEXT);
    await readAndContinue(user);
    await signWith(user);

    // The ticket request is in flight; the password is already gone.
    await waitFor(() => expect(ticketRequests(seen)).toHaveLength(1));
    expect(screen.getByLabelText("Your password")).toHaveValue("");
    expect(ticketRequests(seen)[0]?.body).toEqual({ password: PASSWORD });

    answer(json(201, { ticket: TICKET, expires_at: "2026-11-23T10:02:00Z" }));
    expect(await screen.findByRole("heading", { name: "Done" })).toBeInTheDocument();
    for (const r of seen) {
      expect(r.url).not.toContain("horse");
      if (r.url !== "/api/auth/signing-ticket") expect(JSON.stringify(r.body ?? "")).not.toContain(PASSWORD);
    }
    expect(JSON.stringify({ ...sessionStorage })).not.toContain(PASSWORD);
    expect(localStorage.length).toBe(0);
  });

  it.each([
    ["the command", "command"],
    ["the signing-ticket request", "ticket"],
  ])("signing_expired_ticket_reprompts_password (%s)", async (_label, where) => {
    const expired = () =>
      json(401, { error: "reauthentication_required", message: "re-authenticate" });
    let tickets = 0;
    const { seen } = mockFetch(
      ...base,
      on("POST", "/api/auth/signing-ticket", () => {
        tickets += 1;
        return where === "ticket" && tickets === 1
          ? expired()
          : json(201, { ticket: `${TICKET}-${tickets}`, expires_at: "2026-11-23T10:02:00Z" });
      }),
      on("POST", TRANSITIONS, (req) =>
        where === "command" && (req.body as { signing_ticket: string }).signing_ticket === `${TICKET}-1`
          ? expired()
          : json(201, transitioned({ result: "ok" })),
      ),
    );
    const { user, onResult } = setup();
    await open(user);
    await screen.findByText(APPROVE_TEXT);
    await readAndContinue(user);
    await signWith(user);

    expect(await screen.findByRole("alert")).toHaveTextContent(
      "Your password confirmation expired. Enter your password again to sign.",
    );
    expect(screen.getByLabelText("Your password")).toHaveValue("");
    // Not a sign-out: the session and the dialog stay.
    expect(sessionStorage.getItem(TOKEN_KEY)).toBe("tok-1");
    expect(screen.getByRole("dialog")).toBeInTheDocument();
    expect(onResult).not.toHaveBeenCalled();

    await signWith(user);
    expect(await screen.findByRole("heading", { name: "Done" })).toBeInTheDocument();
    const cmds = seen.filter((r) => r.url === TRANSITIONS);
    expect((cmds.at(-1)?.body as { statement_hash: string }).statement_hash).toBe(HASH_APPROVE);
  });

  it("wrong_password_shows_error_and_stays", async () => {
    const { seen } = mockFetch(
      ...base,
      on("POST", "/api/auth/signing-ticket", () =>
        json(401, { error: "invalid_credentials", message: "invalid username or password" }),
      ),
    );
    const { user } = setup();
    await open(user);
    await screen.findByText(APPROVE_TEXT);
    await readAndContinue(user);
    await signWith(user, "wrong");
    expect(await screen.findByRole("alert")).toHaveTextContent("Wrong password. Try again.");
    expect(screen.getByLabelText("Your password")).toHaveValue("");
    expect(screen.getByRole("button", { name: "Sign" })).toBeEnabled();
    expect(sessionStorage.getItem(TOKEN_KEY)).toBe("tok-1");
    expect(seen.some((r) => r.url === TRANSITIONS)).toBe(false);
  });

  it("too_many_attempts_shows_wait", async () => {
    mockFetch(
      ...base,
      on("POST", "/api/auth/signing-ticket", () =>
        json(
          429,
          { error: "too_many_attempts", message: "too many failed attempts; retry later" },
          { "Retry-After": "120" },
        ),
      ),
    );
    const { user } = setup();
    await open(user);
    await screen.findByText(APPROVE_TEXT);
    await readAndContinue(user);
    await signWith(user);
    expect(await screen.findByRole("alert")).toHaveTextContent(
      "Too many failed attempts. Wait 2 minutes, then try again.",
    );
  });

  it("missing_statement_explained", async () => {
    const { seen } = mockFetch(...base, ticketOk);
    const { user, onResult } = setup("override");
    const dialog = await open(user);
    expect(
      await within(dialog).findByText(/define no statement for this action, so it can't be signed/),
    ).toBeInTheDocument();
    expect(within(dialog).queryByLabelText("Your password")).toBeNull();
    expect(within(dialog).queryByRole("checkbox")).toBeNull();
    await user.click(within(dialog).getByRole("button", { name: "Close" }));
    await waitFor(() => expect(onResult).toHaveBeenCalledWith({ kind: "cancelled" }));
    expect(ticketRequests(seen)).toHaveLength(0);
  });

  it("refusal_shown_in_plain_words_with_reasons", async () => {
    const decision = {
      verdict: "red",
      controls: [],
      reasons: [
        { code: "area-closed", source: "site", message: "The plant room is closed.", related: [] },
      ],
      evaluated_at: "2026-11-23T10:00:00Z",
      packs: [],
    };
    mockFetch(
      ...base,
      ticketOk,
      on("POST", TRANSITIONS, () =>
        json(201, transitioned({ result: "error", error: "Blocked" }, decision)),
      ),
    );
    const { user, onResult } = setup();
    await open(user);
    await screen.findByText(APPROVE_TEXT);
    await readAndContinue(user);
    await signWith(user);
    expect(
      await screen.findByRole("heading", { name: /Not allowed: the safety check blocks this/ }),
    ).toBeInTheDocument();
    expect(screen.getByText("The plant room is closed.")).toBeInTheDocument();
    expect(screen.getByText("Not allowed")).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "Close" }));
    await waitFor(() => expect(onResult.mock.calls[0]?.[0].kind).toBe("refused"));
  });

  it("statement_mismatch_reads_again_with_fresh_text", async () => {
    let stmts = statements;
    const newText = "Revised: I confirm the area is isolated and tested.";
    const { seen } = mockFetch(
      on("GET", "/api/whoami", () => json(200, { actor: "actor-1", account: "acc-1" })),
      on("GET", "/api/sites/s1/statements", () => json(200, stmts)),
      ticketOk,
      on("POST", TRANSITIONS, (req) => {
        const hash = (req.body as { statement_hash: string }).statement_hash;
        if (hash === HASH_APPROVE) {
          stmts = [{ ...approveStatement, version: 4, text: newText, hash: "c".repeat(64) }];
          return json(201, transitioned({ result: "error", error: "StatementMismatch" }));
        }
        return json(201, transitioned({ result: "ok" }));
      }),
    );
    const { user } = setup();
    await open(user);
    await screen.findByText(APPROVE_TEXT);
    await readAndContinue(user);
    await signWith(user);
    expect(
      await screen.findByRole("heading", { name: "The statement changed. Please read it again." }),
    ).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "Read the statement again" }));
    expect(await screen.findByText(newText)).toBeInTheDocument();
    expect(screen.getByRole("checkbox", { name: "I have read this statement" })).not.toBeChecked();
    await readAndContinue(user);
    await signWith(user);
    expect(await screen.findByRole("heading", { name: "Done" })).toBeInTheDocument();
    const cmds = seen.filter((r) => r.url === TRANSITIONS);
    expect((cmds.at(-1)?.body as { statement_hash: string }).statement_hash).toBe("c".repeat(64));
  });

  it("escape_cancels_and_returns_focus", async () => {
    const { seen } = mockFetch(...base, ticketOk);
    const { user, onResult } = setup();
    await open(user);
    await screen.findByText(APPROVE_TEXT);
    await readAndContinue(user);
    await user.type(await screen.findByLabelText("Your password"), PASSWORD);
    await user.keyboard("{Escape}");
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    await waitFor(() => expect(onResult).toHaveBeenCalledWith({ kind: "cancelled" }));
    await waitFor(() => expect(screen.getByRole("button", { name: "Start" })).toHaveFocus());
    expect(ticketRequests(seen)).toHaveLength(0);
  });

  it("cancel_while_ticket_pending_sends_nothing", async () => {
    let answer: (r: Response) => void = () => undefined;
    const { seen } = mockFetch(
      ...base,
      (req) =>
        req.url === "/api/auth/signing-ticket"
          ? new Promise<Response>((resolve) => (answer = resolve))
          : undefined,
      on("POST", TRANSITIONS, () => json(201, transitioned({ result: "ok" }))),
    );
    const { user, onResult } = setup();
    await open(user);
    await screen.findByText(APPROVE_TEXT);
    await readAndContinue(user);
    await signWith(user);
    await waitFor(() => expect(ticketRequests(seen)).toHaveLength(1));
    await user.click(screen.getByRole("button", { name: "Cancel" }));
    await waitFor(() => expect(onResult).toHaveBeenCalledWith({ kind: "cancelled" }));
    answer(json(201, { ticket: TICKET, expires_at: "2026-11-23T10:02:00Z" }));
    await new Promise((r) => setTimeout(r, 20));
    expect(seen.some((r) => r.url === TRANSITIONS)).toBe(false);
  });

  it("transport_error_offers_retry", async () => {
    let calls = 0;
    mockFetch(
      ...base,
      ticketOk,
      on("POST", TRANSITIONS, () => {
        calls += 1;
        return calls === 1
          ? json(503, { error: "busy", message: "The site is busy. Try again." }, { "Retry-After": "1" })
          : json(201, transitioned({ result: "ok" }));
      }),
    );
    const { user } = setup();
    await open(user);
    await screen.findByText(APPROVE_TEXT);
    await readAndContinue(user);
    await signWith(user);
    expect(await screen.findByRole("alert")).toHaveTextContent("The site is busy. Try again.");
    await user.click(screen.getByRole("button", { name: "Try again" }));
    await signWith(user);
    expect(await screen.findByRole("heading", { name: "Done" })).toBeInTheDocument();
  });
});
