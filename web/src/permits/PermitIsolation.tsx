// A permit's isolation status, one line per system it names: needed
// isolated (in order when the permit joined a verified isolation covering
// it, else "Isolation missing" and why) or needed live (not locked out, or
// locked out under which isolation). Join and Leave are the server's
// `can_join` / `can_leave`, each signed. The gate status per system is the
// server's `satisfied`; nothing here decides it.

import { Button } from "@/components/ui/button";
import { cn } from "@/lib/utils";

import { api, apiPath, userMessage } from "../api/client";
import type { Recorded } from "../api/events";
import { useIsolations, type CertificateView, type PermitSystemView, type PermitView } from "../api/queries";
import { copy } from "../copy";
import { ErrorNotice } from "../app/Notice";
import { certificatesById, holdersText, systemName, systemNames, useIsolationSign } from "../isolations/model";
import { Outcome } from "../outcome/Outcome";
import { SectionCard, usePermitHeading } from "./section";

/** The systems the permit names (absent from views older than isolations). */
export function permitSystems(p: PermitView): PermitSystemView[] {
  return p.systems ?? [];
}

/** Systems needed isolated whose isolation is not in order (the Issue/Resume gate). */
export function missingIsolation(p: PermitView): PermitSystemView[] {
  return permitSystems(p).filter((s) => s.need === "isolated" && !s.satisfied);
}

/** Why a system's isolation is missing; null without the certificates (never a guess). */
function why(s: PermitSystemView, certificates: ReadonlyMap<string, CertificateView> | undefined): string | null {
  if (certificates === undefined) return null;
  const lost = s.joined.filter((c) => certificates.get(c)?.state === "lost");
  if (lost.length > 0) return copy.permits.joinedLost(lost.join(", "));
  const cover = s.covered_by ?? null;
  if (cover !== null && !s.joined.includes(cover)) return copy.permits.notJoined(cover);
  if (s.joined.length > 0) return copy.permits.joinedNotVerified(s.joined.join(", "));
  return copy.permits.noVerified;
}

export function PermitIsolation({ site, permit: p, stale }: { site: string; permit: PermitView; stale: boolean }) {
  const needs = permitSystems(p);
  const isolations = useIsolations(site, { enabled: needs.length > 0 });
  const { sign, dialog, last } = useIsolationSign(site);
  const H = usePermitHeading(2);
  if (needs.length === 0) return null;

  const names = systemNames(isolations.data);
  // Undefined until read (or when the read failed): reasons that depend on it are left out.
  const certificates = isolations.data === undefined ? undefined : certificatesById(isolations.data);
  const heldBy = new Map((isolations.data?.systems ?? []).map((s) => [s.id, s.held_by]));
  const canJoin = p.can_join ?? [];
  const canLeave = p.can_leave ?? [];
  const base = apiPath`/api/sites/${site}/permits/${p.id}/isolations`;

  const join = (certificate: string) =>
    void sign("join_isolation", (sig) => api.post<Recorded>(base, { certificate, ...sig }));
  const leave = (certificate: string) =>
    void sign("leave_isolation", (sig) =>
      api.del<Recorded>(`${base}/${encodeURIComponent(certificate)}`, undefined, sig),
    );

  return (
    <SectionCard title={copy.permits.isolation} id="permit-isolation">
      {isolations.isPending && <p className="text-sm text-muted-foreground">{copy.permits.isolationLoading}</p>}
      {isolations.isError && (
        <ErrorNotice
          message={`${copy.isolations.loadFailed} ${userMessage(isolations.error)}`}
          onRetry={() => void isolations.refetch()}
        />
      )}
      <ul className="grid gap-2.5">
        {needs.map((s) => {
          const isolated = s.need === "isolated";
          const held = heldBy.get(s.system) ?? [];
          const reason = isolated && !s.satisfied ? why(s, certificates) : null;
          return (
            <li
              key={s.system}
              className={cn(
                "grid gap-0.5 rounded-xl bg-tile px-3.5 py-2.5 text-sm",
                // Not in order: an ink bar and weight, never a safety colour.
                !s.satisfied && "border-l-4 border-l-foreground",
              )}
            >
              <p className="font-bold">
                {systemName(names, s.system)}{" "}
                <span className="font-normal text-muted-foreground">
                  · {isolated ? copy.permits.needIsolated : copy.permits.needLive}
                </span>
              </p>
              {isolated && s.satisfied && <p>{copy.permits.isolatedUnder(s.covered_by ?? s.joined.join(", "))}</p>}
              {isolated && !s.satisfied && (
                <>
                  <p className="font-extrabold">{copy.permits.isolationMissing}</p>
                  {reason !== null && <p className="text-muted-foreground">{reason}</p>}
                </>
              )}
              {!isolated && (
                <p className={cn(!s.satisfied && "font-extrabold")}>
                  {s.satisfied
                    ? copy.permits.liveOk
                    : held.length > 0
                      ? copy.permits.lockedOutUnder(holdersText(held, certificates))
                      : copy.permits.lockedOut}
                </p>
              )}
            </li>
          );
        })}
      </ul>
      {(canJoin.length > 0 || canLeave.length > 0) && (
        <div className="grid gap-2">
          {canJoin.map((c) => (
            <Button
              key={`join-${c}`}
              type="button"
              className="h-11 w-full font-bold md:h-10"
              disabled={stale}
              onClick={() => join(c)}
            >
              {copy.permits.joinIsolation(c)}
            </Button>
          ))}
          {canLeave.map((c) => (
            <Button
              key={`leave-${c}`}
              type="button"
              variant="outline"
              className="h-11 w-full font-bold md:h-10"
              disabled={stale}
              onClick={() => leave(c)}
            >
              {copy.permits.leaveIsolation(c)}
            </Button>
          ))}
        </div>
      )}
      {last !== null && (
        <div aria-live="polite">
          <H className="sr-only">{copy.permits.lastOutcome}</H>
          <Outcome event={last} />
        </div>
      )}
      {dialog}
    </SectionCard>
  );
}
