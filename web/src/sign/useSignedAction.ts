// Runs one signed action through the signing dialog. `run` opens the dialog
// for a statement action; the dialog gets a signing ticket and calls `send`
// with it and the hash of the statement it displayed. The promise settles
// when the dialog closes: with the last recorded event (success or
// refusal), or "cancelled" when nothing was recorded.
//
// Render `dialog` somewhere in the calling screen.

import { createElement, useCallback, useRef, useState, type ReactNode } from "react";

import type { EventBody, Recorded, TrainingRefusal } from "../api/events";
import type { ExplainContext } from "../outcome/explain";
import { SignDialog } from "./SignDialog";

export interface Signature {
  signing_ticket: string;
  statement_hash: string;
}

export type SendSigned = (sig: Signature) => Promise<Recorded>;

export interface SignedResult {
  kind: "ok" | "refused" | "cancelled";
  event?: EventBody;
  /** A training refusal's details (the courses not current), with `event`. */
  refusal?: TrainingRefusal | null;
}

export interface SignOptions {
  /** Facts for explaining a refusal that the event does not carry. */
  context?: ExplainContext;
}

interface Pending {
  id: number;
  action: string;
  send: SendSigned;
  options: SignOptions;
  resolve: (r: SignedResult) => void;
}

export function useSignedAction(site: string): {
  run(action: string, send: SendSigned, options?: SignOptions): Promise<SignedResult>;
  dialog: ReactNode;
} {
  const [pending, setPending] = useState<Pending | null>(null);
  const current = useRef<Pending | null>(null);
  const nextId = useRef(0);

  const run = useCallback(
    (action: string, send: SendSigned, options: SignOptions = {}) =>
      new Promise<SignedResult>((resolve) => {
        // One signing at a time: a dialog already open is cancelled.
        current.current?.resolve({ kind: "cancelled" });
        nextId.current += 1;
        const next: Pending = { id: nextId.current, action, send, options, resolve };
        current.current = next;
        setPending(next);
      }),
    [],
  );

  const dialog =
    pending === null
      ? null
      : createElement(SignDialog, {
          key: pending.id,
          site,
          action: pending.action,
          send: pending.send,
          context: pending.options.context,
          onDone: (result: SignedResult) => {
            pending.resolve(result);
            if (current.current?.id === pending.id) {
              current.current = null;
              setPending(null);
            }
          },
        });

  return { run, dialog };
}
