// The one signing dialog for every signed action:
//   statement (full text, "I have read this") → password → sending → outcome.
// The statement shown is fetched after the dialog opens and frozen while it
// is read; the `statement_hash` sent is that statement's `hash`. The
// password is sent only to get a signing ticket and is cleared as soon as
// that request is made; the ticket lives only for the one send.

import * as Dialog from "@radix-ui/react-dialog";
import { useQueryClient } from "@tanstack/react-query";
import { useEffect, useRef, useState, type FormEvent } from "react";

import { ApiError, api, userMessage, type SigningTicketResponse } from "../api/client";
import type { EventBody } from "../api/events";
import { keys } from "../api/keys";
import { useStatements, type StatementView } from "../api/queries";
import { copy } from "../copy";
import type { ExplainContext } from "../outcome/explain";
import { Outcome, isRefusal, outcomeOf } from "../outcome/Outcome";
import type { SendSigned, SignedResult } from "./useSignedAction";

type Step =
  | { name: "statement" }
  | { name: "password"; notice: string | null }
  | { name: "sending" }
  | { name: "outcome"; event: EventBody }
  /** The send failed in transport (no recorded outcome to show). */
  | { name: "failed"; message: string };

/** Plain words for a failed signing-ticket request. */
function ticketError(e: unknown): string {
  if (e instanceof ApiError) {
    if (e.code === "invalid_credentials") return copy.sign.wrongPassword;
    if (e.code === "reauthentication_required") return copy.sign.reauthenticate;
    if (e.status === 429) return copy.sign.tooManyAttempts(e.retryAfter);
  }
  return userMessage(e);
}

/** Plain words for a send that got no recorded outcome. */
function sendError(e: unknown): string {
  if (e instanceof ApiError && (e.code === "timeout" || e.code === "outcome_unknown")) {
    return copy.sign.outcomeUnknown;
  }
  return userMessage(e);
}

function errorName(event: EventBody): string | undefined {
  const o = outcomeOf(event);
  return o.result === "error" ? o.error : undefined;
}

export function SignDialog({
  site,
  action,
  send,
  context,
  onDone,
}: {
  site: string;
  /** The statement action: a transition name, `confirm_control`, `override`, `activate_packs`. */
  action: string;
  send: SendSigned;
  context?: ExplainContext;
  onDone: (result: SignedResult) => void;
}) {
  const queryClient = useQueryClient();
  const statements = useStatements(site);
  // Only statements fetched after this time are shown (on open, and again
  // after "read again"), so the text is the server's current one.
  const [freshAfter, setFreshAfter] = useState(() => Date.now());
  /** The statement on screen: undefined until fetched, null if the packs define none. */
  const [shown, setShown] = useState<StatementView | null | undefined>(undefined);
  const [read, setRead] = useState(false);
  const [password, setPassword] = useState("");
  const [busy, setBusy] = useState(false);
  const [step, setStep] = useState<Step>({ name: "statement" });
  const lastEvent = useRef<EventBody | null>(null);
  const open = useRef(true);
  // Focus goes back where it was when the dialog opened (there is no
  // Radix trigger to return to).
  const [returnFocus] = useState(() =>
    document.activeElement instanceof HTMLElement ? document.activeElement : null,
  );

  useEffect(() => {
    open.current = true;
    return () => {
      open.current = false;
    };
  }, []);

  const { data, dataUpdatedAt, isFetching } = statements;
  useEffect(() => {
    if (shown !== undefined || data === undefined || isFetching || dataUpdatedAt < freshAfter) return;
    setShown(data.find((s) => s.action === action) ?? null);
  }, [shown, data, isFetching, dataUpdatedAt, freshAfter, action]);

  function close() {
    open.current = false;
    const event = lastEvent.current;
    onDone(event === null ? { kind: "cancelled" } : { kind: isRefusal(event) ? "refused" : "ok", event });
  }

  function readAgain() {
    setShown(undefined);
    setRead(false);
    setStep({ name: "statement" });
    setFreshAfter(Date.now());
    void queryClient.invalidateQueries({ queryKey: keys.statements(site) });
  }

  async function sign(e: FormEvent<HTMLFormElement>) {
    e.preventDefault();
    if (busy || shown === undefined || shown === null) return;
    const statement = shown;
    setBusy(true);
    let ticket: string;
    try {
      const request = api.post<SigningTicketResponse>("/api/auth/signing-ticket", { password });
      // The password is not kept: cleared as soon as the ticket is asked for.
      setPassword("");
      ticket = (await request).ticket;
    } catch (err) {
      setPassword("");
      setBusy(false);
      setStep({ name: "password", notice: ticketError(err) });
      return;
    }
    // Cancelled while the ticket was on its way: nothing is signed.
    if (!open.current) return;
    setBusy(false);
    setStep({ name: "sending" });
    try {
      const recorded = await send({ signing_ticket: ticket, statement_hash: statement.hash });
      lastEvent.current = recorded.event;
      setStep({ name: "outcome", event: recorded.event });
    } catch (err) {
      if (err instanceof ApiError && err.code === "reauthentication_required") {
        setStep({ name: "password", notice: copy.sign.reauthenticate });
      } else {
        setStep({ name: "failed", message: sendError(err) });
      }
    }
  }

  const sending = step.name === "sending";

  return (
    <Dialog.Root
      open
      onOpenChange={(next) => {
        if (!next && !sending) close();
      }}
    >
      <Dialog.Portal>
        <Dialog.Overlay className="sign-dialog__overlay" />
        <Dialog.Content
          className="sign-dialog"
          onEscapeKeyDown={(e) => {
            // The outcome of an action on its way must be seen.
            if (sending) e.preventDefault();
          }}
          onCloseAutoFocus={(e) => {
            e.preventDefault();
            if (returnFocus?.isConnected === true) returnFocus.focus();
          }}
          onPointerDownOutside={(e) => e.preventDefault()}
          onInteractOutside={(e) => e.preventDefault()}
        >
          <Dialog.Title className="sign-dialog__title">{copy.sign.title(action)}</Dialog.Title>
          <Dialog.Description className="muted">{copy.sign.intro}</Dialog.Description>

          {step.name === "statement" && (
            <StatementStep
              shown={shown}
              loadError={statements.isError && shown === undefined ? userMessage(statements.error) : null}
              onRetryLoad={() => void statements.refetch()}
              read={read}
              onRead={setRead}
              onContinue={() => setStep({ name: "password", notice: null })}
              onCancel={close}
            />
          )}

          {step.name === "password" && (
            <form className="form" method="post" onSubmit={(e) => void sign(e)}>
              <label className="field">
                <span>{copy.sign.password}</span>
                <input
                  name="password"
                  type="password"
                  autoComplete="current-password"
                  required
                  autoFocus
                  value={password}
                  onChange={(e) => setPassword(e.target.value)}
                />
              </label>
              <p className="muted small">{copy.sign.passwordIntro}</p>
              {step.notice !== null && (
                <p className="notice notice--error" role="alert">
                  <span aria-hidden="true" className="notice__icon">
                    !
                  </span>
                  {step.notice}
                </p>
              )}
              {busy && (
                <p className="muted" role="status">
                  {copy.sign.checking}
                </p>
              )}
              <div className="sign-dialog__actions">
                <button type="submit" className="button button--primary" disabled={busy}>
                  {copy.sign.submit}
                </button>
                <button
                  type="button"
                  className="button"
                  onClick={() => setStep({ name: "statement" })}
                  disabled={busy}
                >
                  {copy.sign.back}
                </button>
                <button type="button" className="button button--quiet" onClick={close}>
                  {copy.sign.cancel}
                </button>
              </div>
            </form>
          )}

          {sending && (
            <p className="sign-dialog__sending" role="status">
              {copy.sign.sending}
            </p>
          )}

          {step.name === "outcome" && (
            <>
              <Outcome event={step.event} context={context} autoFocus />
              <div className="sign-dialog__actions">
                {errorName(step.event) === "StatementMismatch" && (
                  <button type="button" className="button button--primary" onClick={readAgain}>
                    {copy.sign.readAgain}
                  </button>
                )}
                {errorName(step.event) === "ReauthenticationStale" && (
                  <button
                    type="button"
                    className="button button--primary"
                    onClick={() => setStep({ name: "password", notice: null })}
                  >
                    {copy.sign.tryAgain}
                  </button>
                )}
                <button type="button" className="button" onClick={close}>
                  {copy.sign.close}
                </button>
              </div>
            </>
          )}

          {step.name === "failed" && (
            <>
              <p className="notice notice--error" role="alert">
                <span aria-hidden="true" className="notice__icon">
                  !
                </span>
                {step.message}
              </p>
              <p className="muted small">{copy.sign.retryNeedsPassword}</p>
              <div className="sign-dialog__actions">
                <button
                  type="button"
                  className="button button--primary"
                  onClick={() => setStep({ name: "password", notice: null })}
                >
                  {copy.sign.tryAgain}
                </button>
                <button type="button" className="button" onClick={close}>
                  {copy.sign.close}
                </button>
              </div>
            </>
          )}
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  );
}

function StatementStep({
  shown,
  loadError,
  onRetryLoad,
  read,
  onRead,
  onContinue,
  onCancel,
}: {
  shown: StatementView | null | undefined;
  loadError: string | null;
  onRetryLoad: () => void;
  read: boolean;
  onRead: (read: boolean) => void;
  onContinue: () => void;
  onCancel: () => void;
}) {
  if (loadError !== null) {
    return (
      <>
        <p className="notice notice--error" role="alert">
          <span aria-hidden="true" className="notice__icon">
            !
          </span>
          {copy.sign.loadFailed} {loadError}
        </p>
        <div className="sign-dialog__actions">
          <button type="button" className="button button--primary" onClick={onRetryLoad}>
            {copy.errors.retry}
          </button>
          <button type="button" className="button button--quiet" onClick={onCancel}>
            {copy.sign.cancel}
          </button>
        </div>
      </>
    );
  }
  if (shown === undefined) {
    return (
      <p className="muted" role="status">
        {copy.sign.loading}
      </p>
    );
  }
  if (shown === null) {
    return (
      <>
        <p className="notice">{copy.sign.missingStatement}</p>
        <div className="sign-dialog__actions">
          <button type="button" className="button" onClick={onCancel}>
            {copy.sign.close}
          </button>
        </div>
      </>
    );
  }
  return (
    <>
      <div
        className="sign-dialog__statement"
        role="region"
        aria-label={copy.sign.statementLabel}
        tabIndex={0}
      >
        {shown.text}
      </div>
      <p className="muted small">{copy.sign.statementMeta(shown.id, shown.version, shown.pack)}</p>
      <label className="sign-dialog__ack">
        <input type="checkbox" checked={read} onChange={(e) => onRead(e.target.checked)} />
        <span>{copy.sign.readAck}</span>
      </label>
      <div className="sign-dialog__actions">
        <button type="button" className="button button--primary" disabled={!read} onClick={onContinue}>
          {copy.sign.continue}
        </button>
        <button type="button" className="button button--quiet" onClick={onCancel}>
          {copy.sign.cancel}
        </button>
      </div>
    </>
  );
}
