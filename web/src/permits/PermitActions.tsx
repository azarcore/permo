// The actions the server says the caller may take on a permit now: one
// button per `allowed_transitions` entry and per `can_confirm` control kind,
// nothing else (the UI never decides who may do what). Every action is
// signed through the signing dialog; whatever the result (done, refused,
// cancelled — a timed-out send may still have been recorded), the permit is
// re-fetched so the screen shows the server's view.

import { useQueryClient } from "@tanstack/react-query";
import { useId, useState, type FormEvent } from "react";

import { api, apiPath } from "../api/client";
import type { EventBody, Recorded, Transition } from "../api/events";
import { keys } from "../api/keys";
import type { CatalogView, MemberView, PermitView } from "../api/queries";
import { copy, transitionButton } from "../copy";
import type { ExplainContext } from "../outcome/explain";
import { Outcome } from "../outcome/Outcome";
import { actorLabel } from "../people/ActorName";
import { useSignedAction, type Signature } from "../sign/useSignedAction";

/** A transition that needs more input before it can be signed. */
type Asking = { kind: "suspend" } | { kind: "handover" };

interface Last {
  event: EventBody;
  context: ExplainContext;
}

/** The transition body for a name with no parameters (also one this client does not know). */
function plainTransition(name: string): Transition {
  return { name } as Transition;
}

export function PermitActions({
  site,
  permit,
  catalog,
  members,
  stale,
}: {
  site: string;
  permit: PermitView;
  catalog: CatalogView | undefined;
  members: readonly MemberView[] | undefined;
  /** The permit shown is old data (its last refetch failed): no action is offered. */
  stale: boolean;
}) {
  const queryClient = useQueryClient();
  const { run, dialog } = useSignedAction(site);
  const formId = useId();
  const [asking, setAsking] = useState<Asking | null>(null);
  const [reason, setReason] = useState("");
  const [to, setTo] = useState("");
  const [error, setError] = useState<string | null>(null);
  const [last, setLast] = useState<Last | null>(null);

  // A refetch that no longer allows the transition being asked for closes its form.
  if (asking !== null && !permit.allowed_transitions.includes(asking.kind)) {
    setAsking(null);
    setError(null);
    setReason("");
    setTo("");
  }

  const permitType = catalog?.permit_types.find((t) => t.id === permit.permit_type);
  const handoverTargets = (members ?? []).filter((m) => m.actor !== permit.holder);

  async function sign(action: string, send: (sig: Signature) => Promise<Recorded>, context: ExplainContext) {
    setLast(null);
    const result = await run(action, send, { context });
    if (result.event !== undefined) setLast({ event: result.event, context });
    // After any result: a refusal changes nothing, but a concurrent change
    // or a timed-out send that was recorded must show.
    void queryClient.invalidateQueries({ queryKey: keys.permits(site) });
  }

  function transition(body: Transition) {
    const context: ExplainContext = {
      neededRoles: permitType?.approvals[body.name],
      fromState: permit.state,
    };
    return sign(
      body.name,
      (sig) =>
        api.post<Recorded>(apiPath`/api/sites/${site}/permits/${permit.id}/transitions`, {
          transition: body,
          ...sig,
        }),
      context,
    );
  }

  function confirmControl(kind: string) {
    const role = catalog?.controls.find((c) => c.kind === kind)?.confirm_role;
    return sign(
      "confirm_control",
      (sig) =>
        api.post<Recorded>(apiPath`/api/sites/${site}/permits/${permit.id}/controls`, {
          control: kind,
          ...sig,
        }),
      { neededRoles: role === undefined ? undefined : [role], fromState: permit.state },
    );
  }

  function start(name: string) {
    setError(null);
    if (name === "suspend" || name === "handover") {
      setAsking({ kind: name });
      return;
    }
    setAsking(null);
    void transition(plainTransition(name));
  }

  function stopAsking() {
    setAsking(null);
    setError(null);
    setReason("");
    setTo("");
  }

  function submitAsked(e: FormEvent<HTMLFormElement>) {
    e.preventDefault();
    if (asking === null || stale) return;
    if (asking.kind === "suspend") {
      const text = reason.trim();
      if (text === "") {
        setError(copy.permits.reasonRequired);
        return;
      }
      stopAsking();
      void transition({ name: "suspend", reason: text });
    } else {
      if (to === "") {
        setError(copy.permits.memberRequired);
        return;
      }
      stopAsking();
      void transition({ name: "handover", to });
    }
  }

  const headingId = `${formId}-title`;
  const errorId = `${formId}-error`;
  const none = permit.allowed_transitions.length === 0 && permit.can_confirm.length === 0;

  // Nothing open and nothing to show: the "Waiting on" panel says so. The
  // dialog stays at the same place in the tree either way, so a permit
  // update that removes the last action does not reset an open signing.
  const empty = none && asking === null && last === null;

  // The first button is the primary action, as a block button.
  const firstClass = (i: number) => (i === 0 ? "button button--primary button--block" : "button");
  return (
    <>
      {!empty && (
        <section className="permit-actions" aria-labelledby={headingId}>
          <h2 id={headingId} className="visually-hidden">
            {copy.permits.actions}
          </h2>
          {!none && (
            <>
              <div className="permit-actions__buttons">
                {permit.allowed_transitions.map((name, i) => (
                  <button
                    key={name}
                    type="button"
                    className={firstClass(i)}
                    aria-expanded={name === "suspend" || name === "handover" ? asking?.kind === name : undefined}
                    disabled={stale}
                    onClick={() => start(name)}
                  >
                    {transitionButton(name)}
                  </button>
                ))}
                {permit.can_confirm.map((kind, i) => (
                  <button
                    key={`confirm-${kind}`}
                    type="button"
                    className={firstClass(permit.allowed_transitions.length + i)}
                    disabled={stale}
                    onClick={() => void confirmControl(kind)}>
                    {copy.permits.confirmControl(kind)}
                  </button>
                ))}
              </div>
              {/* Stale: the "Waiting on" line carries the not-current note. */}
              {!stale && <p className="muted small">{copy.permits.actionsHint}</p>}
            </>
          )}

          {asking !== null && (
            <form className="form permit-actions__ask" onSubmit={submitAsked} noValidate>
              {asking.kind === "suspend" ? (
                <label className="field">
                  <span>{copy.permits.suspendReason}</span>
                  <textarea
                    value={reason}
                    rows={3}
                    autoFocus
                    aria-invalid={error !== null || undefined}
                    aria-describedby={error !== null ? errorId : undefined}
                    onChange={(e) => setReason(e.target.value)}
                  />
                </label>
              ) : handoverTargets.length === 0 ? (
                <p className="notice">{copy.permits.noOtherMembers}</p>
              ) : (
                <label className="field">
                  <span>{copy.permits.handoverTo}</span>
                  <select
                    value={to}
                    autoFocus
                    aria-invalid={error !== null || undefined}
                    aria-describedby={error !== null ? errorId : undefined}
                    onChange={(e) => setTo(e.target.value)}
                  >
                    <option value="">{copy.permits.chooseMember}</option>
                    {handoverTargets.map((m) => (
                      <option key={m.actor} value={m.actor}>
                        {actorLabel(members, m.actor)}
                      </option>
                    ))}
                  </select>
                </label>
              )}
              {error !== null && (
                <p id={errorId} className="small field__error" role="alert">
                  {error}
                </p>
              )}
              <div className="permit-actions__buttons">
                {!(asking.kind === "handover" && handoverTargets.length === 0) && (
                  <button type="submit" className="button button--primary" disabled={stale}>
                    {copy.permits.continueToSign}
                  </button>
                )}
                <button type="button" className="button button--quiet" onClick={stopAsking}>
                  {copy.permits.cancel}
                </button>
              </div>
            </form>
          )}

          {last !== null && (
            <div className="permit-actions__last" aria-live="polite">
              <h3 className="visually-hidden">{copy.permits.lastOutcome}</h3>
              <Outcome event={last.event} context={last.context} />
            </div>
          )}
        </section>
      )}
      {dialog}
    </>
  );
}
