// The actions the server says the caller may take on a permit now: one
// button per `allowed_transitions` entry and per `can_confirm` control kind,
// nothing else (the UI never decides who may do what). Every action is
// signed through the signing dialog; whatever the result (done, refused,
// cancelled — a timed-out send may still have been recorded), the permit is
// re-fetched so the screen shows the server's view.

import { useQueryClient } from "@tanstack/react-query";
import { useId, useState, type FormEvent } from "react";

import { Button } from "@/components/ui/button";
import { Label } from "@/components/ui/label";
import { NativeSelect } from "@/components/ui/native-select";
import { Textarea } from "@/components/ui/textarea";

import { api, apiPath } from "../api/client";
import type { EventBody, Recorded, Transition } from "../api/events";
import { keys } from "../api/keys";
import {
  useModel,
  type CatalogView,
  type MemberView,
  type PermitView,
} from "../api/queries";
import { copy, transitionButton } from "../copy";
import type { ExplainContext } from "../outcome/explain";
import { Outcome } from "../outcome/Outcome";
import { actorLabel } from "../people/ActorName";
import { useNow } from "../app/useNow";
import { evidenceMissing, evidenceOutside } from "../gas/model";
import { WhyLink } from "../help/WhyLink";
import { useSystemNames } from "../isolations/model";
import { useSignedAction, type Signature } from "../sign/useSignedAction";
import { missingIsolation } from "./PermitIsolation";
import { usePermitHeading } from "./section";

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

  const permitType = catalog?.permit_types.find(
    (t) => t.id === permit.permit_type,
  );
  // The isolation gate the server applies to Issue, Resume and an emergency
  // override, said before signing: the systems still missing a verified,
  // joined isolation. (The server does not offer an override it would
  // refuse; an out-of-date view may still show one.)
  const missing = missingIsolation(permit);
  const names = useSystemNames(site, { enabled: missing.length > 0 });
  const gated = [
    ...permit.allowed_transitions
      .filter((t) => t === "issue" || t === "resume")
      .map(transitionButton),
    ...(permit.can_override ? [copy.override.button] : []),
  ];
  // The gas evidence Issue and Resume need, said before signing: the spaces
  // of the work no passing gas test covers now (a pass may have run out
  // since the view was read), and work outside the mapped rooms.
  const now = useNow();
  const gasMissing = evidenceMissing(permit, now);
  const gasOutside = evidenceOutside(permit);
  const model = useModel(site);
  const spaceName = (id: string) =>
    model.data?.spaces.find((s) => s.id === id)?.name ?? id;
  const gasGated = permit.allowed_transitions
    .filter((t) => t === "issue" || t === "resume")
    .map(transitionButton);
  const handoverTargets = (members ?? []).filter(
    (m) => m.actor !== permit.holder,
  );

  async function sign(
    action: string,
    send: (sig: Signature) => Promise<Recorded>,
    context: ExplainContext,
  ) {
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
        api.post<Recorded>(
          apiPath`/api/sites/${site}/permits/${permit.id}/transitions`,
          {
            transition: body,
            ...sig,
          },
        ),
      context,
    );
  }

  function confirmControl(kind: string) {
    const role = catalog?.controls.find((c) => c.kind === kind)?.confirm_role;
    return sign(
      "confirm_control",
      (sig) =>
        api.post<Recorded>(
          apiPath`/api/sites/${site}/permits/${permit.id}/controls`,
          {
            control: kind,
            ...sig,
          },
        ),
      {
        neededRoles: role === undefined ? undefined : [role],
        fromState: permit.state,
      },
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
  const fieldId = `${formId}-field`;
  const none =
    permit.allowed_transitions.length === 0 && permit.can_confirm.length === 0;

  // Nothing open and nothing to show: the "Waiting on" panel says so. The
  // dialog stays at the same place in the tree either way, so a permit
  // update that removes the last action does not reset an open signing.
  const gateLines = missing.length > 0 ? gated : [];
  const gasLines = gasMissing.length > 0 || gasOutside ? gasGated : [];
  // Where Issue, Resume or Accept handover would be: why the server refuses
  // the caller for training (its own role's courses or the holder's).
  const blockedLines = permit.blocked ?? [];
  const empty =
    none &&
    asking === null &&
    last === null &&
    gateLines.length === 0 &&
    gasLines.length === 0 &&
    blockedLines.length === 0;

  const H = usePermitHeading(2);
  const H2 = usePermitHeading(3);
  // The first button is the primary action; every action is full width.
  const variant = (i: number) => (i === 0 ? "default" : "outline");
  return (
    <>
      {!empty && (
        <section className="grid gap-3" aria-labelledby={headingId}>
          <H id={headingId} className="sr-only">
            {copy.permits.actions}
          </H>
          {!none && (
            <>
              <div className="grid gap-2">
                {permit.allowed_transitions.map((name, i) => (
                  <Button
                    key={name}
                    type="button"
                    variant={variant(i)}
                    size="lg"
                    className="h-11 w-full font-bold md:h-10"
                    aria-expanded={
                      name === "suspend" || name === "handover"
                        ? asking?.kind === name
                        : undefined
                    }
                    disabled={stale}
                    onClick={() => start(name)}
                  >
                    {transitionButton(name)}
                  </Button>
                ))}
                {permit.can_confirm.map((kind, i) => (
                  <Button
                    key={`confirm-${kind}`}
                    type="button"
                    variant={variant(permit.allowed_transitions.length + i)}
                    size="lg"
                    className="h-11 w-full font-bold md:h-10"
                    disabled={stale}
                    onClick={() => void confirmControl(kind)}
                  >
                    {copy.permits.confirmControl(kind)}
                  </Button>
                ))}
              </div>
              {/* Stale: the "Waiting on" line carries the not-current note. */}
              {!stale && (
                <p className="text-xs text-muted-foreground">
                  {copy.permits.actionsHint}
                </p>
              )}
            </>
          )}
          {gateLines.map((t) => (
            <p
              key={`gate-${t}`}
              className="border-l-4 border-foreground pl-2 text-sm font-semibold"
            >
              {copy.permits.gateRefuses(
                t,
                missing.map((m) => names.get(m.system) ?? m.system).join(", "),
              )}
            </p>
          ))}
          {blockedLines.map((b) => {
            const line = copy.permits.stepBlocked(
              transitionButton(b.transition),
              b.reason,
            );
            return (
              <div
                key={`blocked-${b.transition}`}
                className="flex items-start justify-between gap-2"
              >
                {/* permit__blocked is a test hook. Ink, not a safety colour. */}
                <p className="permit__blocked border-l-4 border-foreground pl-2 text-sm font-semibold">
                  {line}
                </p>
                <WhyLink site={site} helpKey="blocked-step" facts={[line]} />
              </div>
            );
          })}
          {gasLines.map((t) => (
            <p
              key={`gas-${t}`}
              className="border-l-4 border-foreground pl-2 text-sm font-semibold"
            >
              {gasOutside
                ? copy.permits.gasGateOutside(t)
                : copy.permits.gasGateRefuses(
                    t,
                    gasMissing.map(spaceName).join(", "),
                  )}
            </p>
          ))}

          {asking !== null && (
            <form
              className="grid gap-3 rounded-2xl bg-tile p-4"
              onSubmit={submitAsked}
              noValidate
            >
              {asking.kind === "suspend" ? (
                <div className="grid gap-2">
                  <Label htmlFor={fieldId}>{copy.permits.suspendReason}</Label>
                  <Textarea
                    id={fieldId}
                    value={reason}
                    rows={3}
                    autoFocus
                    className="bg-background"
                    aria-invalid={error !== null || undefined}
                    aria-describedby={error !== null ? errorId : undefined}
                    onChange={(e) => setReason(e.target.value)}
                  />
                </div>
              ) : handoverTargets.length === 0 ? (
                <p className="text-sm">{copy.permits.noOtherMembers}</p>
              ) : (
                <div className="grid gap-2">
                  <Label htmlFor={fieldId}>{copy.permits.handoverTo}</Label>
                  <NativeSelect
                    id={fieldId}
                    value={to}
                    autoFocus
                    className="bg-background"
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
                  </NativeSelect>
                </div>
              )}
              {error !== null && (
                // An input problem: weight and a bar, not a safety colour.
                <p
                  id={errorId}
                  className="border-l-4 border-foreground pl-2 text-sm font-semibold"
                  role="alert"
                >
                  {error}
                </p>
              )}
              <div className="flex flex-wrap gap-2">
                {!(
                  asking.kind === "handover" && handoverTargets.length === 0
                ) && (
                  <Button type="submit" className="font-bold" disabled={stale}>
                    {copy.permits.continueToSign}
                  </Button>
                )}
                <Button type="button" variant="ghost" onClick={stopAsking}>
                  {copy.permits.cancel}
                </Button>
              </div>
            </form>
          )}

          {last !== null && (
            <div aria-live="polite">
              <H2 className="sr-only">{copy.permits.lastOutcome}</H2>
              <Outcome event={last.event} context={last.context} />
            </div>
          )}
        </section>
      )}
      {dialog}
    </>
  );
}
