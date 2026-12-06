// The one signing dialog for every signed action:
//   statement (full text, "I have read this") → password → sending → outcome.
// The statement shown is fetched after the dialog opens and frozen while it
// is read; the `statement_hash` sent is that statement's `hash`. The
// password is sent only to get a signing ticket and is cleared as soon as
// that request is made; the ticket lives only for the one send.

import { useQueryClient } from "@tanstack/react-query";
import { useEffect, useId, useRef, useState, type FormEvent } from "react";

import { Button } from "@/components/ui/button";
import { Checkbox } from "@/components/ui/checkbox";
import { Dialog, DialogContent, DialogDescription, DialogTitle } from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";

import { ApiError, api, userMessage, type SigningTicketResponse } from "../api/client";
import type { EventBody, TrainingRefusal } from "../api/events";
import { keys } from "../api/keys";
import { useStatements, type StatementView } from "../api/queries";
import { Notice } from "../app/Notice";
import { copy } from "../copy";
import { DEMO } from "../demo/mode";
import type { ExplainContext } from "../outcome/explain";
import { Outcome, isRefusal, outcomeOf } from "../outcome/Outcome";
import { DIALOG_ACTIONS, DIALOG_CONTENT } from "../app/dialogStyles";
import type { SendSigned, SignedResult } from "./useSignedAction";

type Step =
  | { name: "statement" }
  | { name: "password"; notice: string | null }
  | { name: "sending" }
  /** `refusal`: a training refusal's details, which the event does not carry. */
  | { name: "outcome"; event: EventBody; refusal: TrainingRefusal | null }
  /**
   * The send failed in transport (no recorded outcome to show). `final`:
   * trying again cannot help (the demo saves nothing).
   */
  | { name: "failed"; message: string; final?: boolean };

/** The demo build's refusal of every write: the signing ends there. */
function demoRefusal(e: unknown): boolean {
  return DEMO && e instanceof ApiError && e.code === "demo_read_only";
}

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
  const passwordId = useId();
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
  const lastRefusal = useRef<TrainingRefusal | null>(null);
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
    onDone(
      event === null
        ? { kind: "cancelled" }
        : { kind: isRefusal(event) ? "refused" : "ok", event, refusal: lastRefusal.current },
    );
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
      if (demoRefusal(err)) setStep({ name: "failed", message: userMessage(err), final: true });
      else setStep({ name: "password", notice: ticketError(err) });
      return;
    }
    // Cancelled while the ticket was on its way: nothing is signed.
    if (!open.current) return;
    setBusy(false);
    setStep({ name: "sending" });
    try {
      const recorded = await send({ signing_ticket: ticket, statement_hash: statement.hash });
      lastEvent.current = recorded.event;
      lastRefusal.current = recorded.refusal ?? null;
      setStep({ name: "outcome", event: recorded.event, refusal: recorded.refusal ?? null });
    } catch (err) {
      if (err instanceof ApiError && err.code === "reauthentication_required") {
        setStep({ name: "password", notice: copy.sign.reauthenticate });
      } else if (demoRefusal(err)) {
        setStep({ name: "failed", message: userMessage(err), final: true });
      } else {
        setStep({ name: "failed", message: sendError(err) });
      }
    }
  }

  const sending = step.name === "sending";

  // Radix Dialog (shadcn): focus is trapped inside while it is open.
  return (
    <Dialog
      open
      onOpenChange={(next) => {
        if (!next && !sending) close();
      }}
    >
      <DialogContent
        showCloseButton={false}
        className={DIALOG_CONTENT}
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
        <div className="grid gap-2">
          <DialogTitle className="text-xl leading-tight font-extrabold tracking-[-0.02em]">{copy.sign.title(action)}</DialogTitle>
          <DialogDescription>{copy.sign.intro}</DialogDescription>
        </div>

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
          <form className="grid gap-4" method="post" onSubmit={(e) => void sign(e)}>
            <div className="grid gap-2">
              <Label htmlFor={passwordId}>{copy.sign.password}</Label>
              <Input
                id={passwordId}
                name="password"
                type="password"
                autoComplete="current-password"
                required
                autoFocus
                className="h-11"
                value={password}
                onChange={(e) => setPassword(e.target.value)}
              />
              <p className="text-xs text-muted-foreground">{copy.sign.passwordIntro}</p>
            </div>
            {step.notice !== null && (
              <Notice tone="problem" role="alert">
                {step.notice}
              </Notice>
            )}
            {busy && (
              <p className="text-sm text-muted-foreground" role="status">
                {copy.sign.checking}
              </p>
            )}
            <div className={DIALOG_ACTIONS}>
              <Button type="submit" disabled={busy}>
                {copy.sign.submit}
              </Button>
              <Button type="button" variant="outline" onClick={() => setStep({ name: "statement" })} disabled={busy}>
                {copy.sign.back}
              </Button>
              <Button type="button" variant="ghost" onClick={close}>
                {copy.sign.cancel}
              </Button>
            </div>
          </form>
        )}

        {sending && (
          <p className="text-sm font-semibold" role="status">
            {copy.sign.sending}
          </p>
        )}

        {step.name === "outcome" && (
          <>
            <Outcome event={step.event} context={context} refusal={step.refusal} autoFocus />
            <div className={DIALOG_ACTIONS}>
              {errorName(step.event) === "StatementMismatch" && (
                <Button type="button" onClick={readAgain}>
                  {copy.sign.readAgain}
                </Button>
              )}
              {errorName(step.event) === "ReauthenticationStale" && (
                <Button type="button" onClick={() => setStep({ name: "password", notice: null })}>
                  {copy.sign.tryAgain}
                </Button>
              )}
              <Button type="button" variant="outline" onClick={close}>
                {copy.sign.close}
              </Button>
            </div>
          </>
        )}

        {step.name === "failed" && (
          <>
            <Notice tone="problem" role="alert">
              {step.message}
            </Notice>
            {step.final !== true && <p className="text-xs text-muted-foreground">{copy.sign.retryNeedsPassword}</p>}
            <div className={DIALOG_ACTIONS}>
              {step.final !== true && (
                <Button type="button" onClick={() => setStep({ name: "password", notice: null })}>
                  {copy.sign.tryAgain}
                </Button>
              )}
              <Button type="button" variant="outline" onClick={close}>
                {copy.sign.close}
              </Button>
            </div>
          </>
        )}
      </DialogContent>
    </Dialog>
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
  const ackId = useId();
  if (loadError !== null) {
    return (
      <>
        <Notice tone="problem" role="alert">
          {copy.sign.loadFailed} {loadError}
        </Notice>
        <div className={DIALOG_ACTIONS}>
          <Button type="button" onClick={onRetryLoad}>
            {copy.errors.retry}
          </Button>
          <Button type="button" variant="ghost" onClick={onCancel}>
            {copy.sign.cancel}
          </Button>
        </div>
      </>
    );
  }
  if (shown === undefined) {
    return (
      <p className="text-sm text-muted-foreground" role="status">
        {copy.sign.loading}
      </p>
    );
  }
  if (shown === null) {
    return (
      <>
        <Notice>{copy.sign.missingStatement}</Notice>
        <div className={DIALOG_ACTIONS}>
          <Button type="button" variant="outline" onClick={onCancel}>
            {copy.sign.close}
          </Button>
        </div>
      </>
    );
  }
  // The full statement, in a bordered scroll area, before the password.
  return (
    <>
      <div className="grid gap-1.5">
        <div
          className="max-h-[40vh] overflow-y-auto rounded-2xl bg-tile px-4 py-3.5 text-sm leading-relaxed whitespace-pre-wrap outline-none focus-visible:ring-[3px] focus-visible:ring-ring"
          role="region"
          aria-label={copy.sign.statementLabel}
          tabIndex={0}
        >
          {shown.text}
        </div>
        <p className="text-xs text-muted-foreground">{copy.sign.statementMeta(shown.id, shown.version, shown.pack)}</p>
      </div>
      <div className="flex items-center gap-3 rounded-xl border border-hairline px-3.5 py-3">
        <Checkbox id={ackId} checked={read} onCheckedChange={(v) => onRead(v === true)} className="size-5" />
        <Label htmlFor={ackId} className="text-sm leading-snug font-semibold">
          {copy.sign.readAck}
        </Label>
      </div>
      <div className={DIALOG_ACTIONS}>
        <Button type="button" disabled={!read} onClick={onContinue}>
          {copy.sign.continue}
        </Button>
        <Button type="button" variant="ghost" onClick={onCancel}>
          {copy.sign.cancel}
        </Button>
      </div>
    </>
  );
}
