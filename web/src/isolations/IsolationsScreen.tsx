// Isolations (lockout/tagout): the site's systems (kind, points, the spaces
// they serve, whether they are locked out now) and the isolation
// certificates that lock them (state, every point with who locked it, the
// permits joined). Everyone with a role at the site sees it and may report
// an isolation lost; defining systems and planning, locking, verifying and
// removing isolations are shown to isolation authorities (and site admins).
// Who may do what is the server's call: every action is signed and its
// recorded outcome shown.

import { useMemo } from "react";
import { useParams } from "react-router";

import { Card } from "@/components/ui/card";
import { cn } from "@/lib/utils";

import { api, apiPath, userMessage } from "../api/client";
import type { Recorded } from "../api/events";
import { useIsolations, useModel, useSiteName, type CertificateView, type SpaceView, type SystemView } from "../api/queries";
import { hasSiteRole, isIsolationAuthority, useSite } from "../api/sites";
import { ErrorNotice } from "../app/Notice";
import { PageHeader } from "../app/PageHeader";
import { DARK_BUTTON, IdPill, SOFT_CARD } from "../app/soft";
import { copy } from "../copy";
import { Outcome } from "../outcome/Outcome";
import { SECTION_TITLE } from "../permits/section";
import { CertificateCard } from "./CertificateCard";
import { certificatesById, holdersText, useIsolationSign } from "./model";
import { PlanForm, SystemForm } from "./SystemForm";

/** Removed certificates last; otherwise in id order, as the server lists them. */
const STATE_ORDER: Record<string, number> = { removed: 1 };

export function IsolationsScreen() {
  const { site = "" } = useParams();
  const siteName = useSiteName(site);
  const siteQuery = useSite(site);
  const isolations = useIsolations(site);
  const model = useModel(site);
  const roles = siteQuery.data?.roles_of_caller;
  const authority = isIsolationAuthority(roles);
  const member = hasSiteRole(roles);

  const spaces = useMemo(() => model.data?.spaces ?? [], [model.data]);
  const spaceById = useMemo(() => new Map(spaces.map((s) => [s.id, s])), [spaces]);
  const systems = useMemo(() => isolations.data?.systems ?? [], [isolations.data]);
  const systemById = useMemo(() => new Map(systems.map((s) => [s.id, s])), [systems]);
  const certificateById = useMemo(() => certificatesById(isolations.data), [isolations.data]);
  const certificates = useMemo(
    () =>
      [...(isolations.data?.certificates ?? [])].sort(
        (a, b) => (STATE_ORDER[a.state] ?? 0) - (STATE_ORDER[b.state] ?? 0),
      ),
    [isolations.data],
  );

  return (
    <section className="grid gap-6" aria-labelledby="isolations-title">
      <PageHeader help="isolations" titleId="isolations-title" eyebrow={siteName} title={copy.isolations.title} subtitle={copy.isolations.intro} />
      {isolations.isPending && <p className="text-sm text-muted-foreground">{copy.isolations.loading}</p>}
      {isolations.isError && (
        <ErrorNotice message={userMessage(isolations.error)} onRetry={() => void isolations.refetch()} />
      )}

      {isolations.data !== undefined && (
        <div className={cn("grid items-start gap-4 md:gap-6", authority && "xl:grid-cols-[minmax(0,3fr)_minmax(0,2fr)]")}>
          <div className="grid min-w-0 gap-6">
            <section className="grid gap-3" aria-labelledby="isolations-systems">
              <h2 id="isolations-systems" className={SECTION_TITLE}>
                {copy.isolations.systems}
              </h2>
              <Card className={cn(SOFT_CARD, "gap-0 overflow-hidden py-0")}>
                {systems.length === 0 ? (
                  <p className="px-5 py-8 text-center text-sm text-muted-foreground">{copy.isolations.noSystems}</p>
                ) : (
                  <ul className="divide-y divide-hairline">
                    {systems.map((s) => (
                      <SystemRow
                        key={s.id}
                        site={site}
                        system={s}
                        spaces={spaceById}
                        certificates={certificateById}
                        authority={authority}
                      />
                    ))}
                  </ul>
                )}
              </Card>
            </section>

            <section className="grid gap-3" aria-labelledby="isolations-certificates">
              <h2 id="isolations-certificates" className={SECTION_TITLE}>
                {copy.isolations.certificates}
              </h2>
              {certificates.length === 0 ? (
                <Card className={cn(SOFT_CARD, "px-5 py-8 text-center text-sm text-muted-foreground")}>
                  {copy.isolations.noCertificates}
                </Card>
              ) : (
                <div className="grid gap-4 lg:grid-cols-2">
                  {certificates.map((c) => (
                    <CertificateCard
                      key={c.id}
                      site={site}
                      certificate={c}
                      systems={systemById}
                      spaces={spaceById}
                      authority={authority}
                      member={member}
                    />
                  ))}
                </div>
              )}
            </section>
          </div>

          {authority && (
            <div className="grid min-w-0 gap-4 md:gap-6">
              <PlanForm site={site} systems={systems} />
              <SystemForm site={site} spaces={spaces} />
            </div>
          )}
        </div>
      )}
    </section>
  );
}

function SystemRow({
  site,
  system: s,
  spaces,
  certificates,
  authority,
}: {
  site: string;
  system: SystemView;
  spaces: ReadonlyMap<string, SpaceView>;
  certificates: ReadonlyMap<string, CertificateView>;
  authority: boolean;
}) {
  const { sign, dialog, last } = useIsolationSign(site);
  const spaceName = (id: string) => spaces.get(id)?.name ?? id;
  const held = s.held_by.length > 0;
  const retire = () =>
    void sign("retire_system", (sig) =>
      api.post<Recorded>(apiPath`/api/sites/${site}/systems/${s.id}/retire`, sig),
    );
  const headingId = `system-${s.id}`;
  return (
    <li className="grid gap-3 px-5 py-4" aria-labelledby={headingId}>
      <div className="flex flex-wrap items-start justify-between gap-2">
        <div className="grid gap-0.5">
          <p id={headingId} className="flex flex-wrap items-center gap-2 font-bold">
            {s.name} <IdPill id={s.id} />
          </p>
          {s.kind !== "" && (
            <p className="text-xs text-muted-foreground">
              {copy.isolations.kind}: {s.kind}
            </p>
          )}
        </div>
        {/* Status in words with weight, never a safety colour. */}
        <span
          className={cn(
            "rounded-lg px-2 py-0.5 text-xs font-bold",
            held ? "bg-foreground text-background" : "bg-tile",
          )}
        >
          {s.retired
            ? copy.isolations.retired
            : held
              ? copy.isolations.heldBy(holdersText(s.held_by, certificates))
              : copy.isolations.notHeld}
        </span>
      </div>
      <p className="text-sm">
        <span className="text-muted-foreground">{copy.isolations.serves}: </span>
        {s.serves.map(spaceName).join(", ")}
      </p>
      <div className="grid gap-1">
        <p className="text-sm text-muted-foreground">{copy.isolations.points}</p>
        <ul className="grid gap-1 text-sm">
          {s.points.map((p) => (
            <li key={p.id}>
              <span className="font-semibold">{p.name}</span>{" "}
              <span className="text-muted-foreground">
                · {spaceName(p.space)} · {p.method}
              </span>
            </li>
          ))}
        </ul>
      </div>
      {authority && !s.retired && !held && (
        <button type="button" className={cn(DARK_BUTTON, "w-fit")} onClick={retire}>
          {copy.isolations.retire(s.name)}
        </button>
      )}
      {last !== null && (
        <div aria-live="polite">
          <h3 className="sr-only">{copy.isolations.lastOutcome}</h3>
          <Outcome event={last} />
        </div>
      )}
      {dialog}
    </li>
  );
}
