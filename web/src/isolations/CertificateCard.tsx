// One isolation certificate: its state, the systems it covers, every point
// with who locked it and when (each point is its own signed lock), who
// verified it, the permits joined and, once reported lost, by whom and why.
// The actions shown follow the state and the caller's roles, a convenience:
// the server decides each signed command and its outcome is shown.

import { Link } from "react-router";

import { Button } from "@/components/ui/button";
import { Card } from "@/components/ui/card";
import { cn } from "@/lib/utils";

import { api, apiPath } from "../api/client";
import type { Recorded } from "../api/events";
import type { CertificateView, SpaceView, SystemView } from "../api/queries";
import { paths } from "../app/paths";
import { IdPill, SOFT_CARD } from "../app/soft";
import { certificateStateName, copy } from "../copy";
import { Outcome } from "../outcome/Outcome";
import { ActorName } from "../people/ActorName";
import { whenShort } from "../permits/format";
import { SECTION_TITLE } from "../permits/section";
import { useIsolationSign } from "./model";
import { ReportLost } from "./ReportLost";

/** A certificate holding its systems and not already reported lost: reporting it lost means something. */
export function reportable(c: CertificateView): boolean {
  if (c.state === "applied" || c.state === "verified") return true;
  return c.state === "draft" && c.points.some((p) => p.locked_by !== null && p.locked_by !== undefined);
}

export function CertificateCard({
  site,
  certificate: c,
  systems,
  spaces,
  authority,
  member,
}: {
  site: string;
  certificate: CertificateView;
  systems: ReadonlyMap<string, SystemView>;
  spaces: ReadonlyMap<string, SpaceView>;
  /** The caller may lock, verify and remove (isolation authority). */
  authority: boolean;
  /** The caller holds a site role (may report it lost). */
  member: boolean;
}) {
  const { sign, dialog, last } = useIsolationSign(site);
  const headingId = `certificate-${c.id}`;
  const systemName = (id: string) => systems.get(id)?.name ?? id;
  const pointOf = (system: string, point: string) => systems.get(system)?.points.find((p) => p.id === point);
  const lost = c.lost ?? null;
  const base = apiPath`/api/sites/${site}/certificates/${c.id}`;

  const lock = (system: string, point: string) =>
    void sign("lock_point", (sig) => api.post<Recorded>(`${base}/locks`, { system, point, ...sig }));
  const verify = () => void sign("verify_isolation", (sig) => api.post<Recorded>(`${base}/verify`, sig));
  const remove = () => void sign("remove_isolation", (sig) => api.post<Recorded>(`${base}/remove`, sig));

  const canVerify = authority && c.state === "applied";
  const canRemove = authority && c.state !== "removed" && c.joined.length === 0;

  return (
    <Card role="region" aria-labelledby={headingId} className={cn(SOFT_CARD, "gap-4 p-5")}>
      <div className="flex flex-wrap items-center justify-between gap-2">
        <h3 id={headingId} className={SECTION_TITLE}>
          {copy.isolations.certificate(c.id)}
        </h3>
        {/* A state, not a verdict: ink on the tile grey. */}
        <span className="rounded-lg bg-tile px-2 py-0.5 text-xs font-bold">{certificateStateName(c.state)}</span>
      </div>
      <p className="-mt-2 text-sm">
        <span className="text-muted-foreground">{copy.isolations.covers}: </span>
        {c.systems.map(systemName).join(", ")}
      </p>

      <ul className="grid gap-2.5">
        {c.points.map((p) => {
          const def = pointOf(p.system, p.point);
          const name = def?.name ?? p.point;
          const locked = p.locked_by !== null && p.locked_by !== undefined;
          return (
            <li key={`${p.system}/${p.point}`} className="grid gap-1 rounded-xl bg-tile px-3.5 py-2.5 text-sm">
              <p className="font-bold">
                {name}{" "}
                <span className="font-normal text-muted-foreground">
                  · {systemName(p.system)}
                  {def !== undefined && <> · {spaces.get(def.space)?.name ?? def.space}</>}
                </span>
              </p>
              {def !== undefined && <p className="text-xs text-muted-foreground">{def.method}</p>}
              {locked ? (
                <p>
                  <span>{copy.isolations.lockedBy} </span>
                  <ActorName id={p.locked_by as string} />
                  {p.locked_at !== undefined && p.locked_at !== null && (
                    <>
                      {" "}
                      <time dateTime={p.locked_at} className="text-muted-foreground">
                        {whenShort(p.locked_at)}
                      </time>
                    </>
                  )}
                </p>
              ) : (
                <div className="flex flex-wrap items-center justify-between gap-2">
                  <span className="font-semibold">{copy.isolations.notLocked}</span>
                  {authority && c.state === "draft" && (
                    <Button type="button" size="sm" className="font-bold" onClick={() => lock(p.system, p.point)}>
                      {copy.isolations.lock(name)}
                    </Button>
                  )}
                </div>
              )}
            </li>
          );
        })}
      </ul>

      {c.verified_by !== undefined && c.verified_by !== null && (
        <p className="text-sm">
          <span>{copy.isolations.verifiedBy} </span>
          <ActorName id={c.verified_by} />
          {c.verified_at !== undefined && c.verified_at !== null && (
            <>
              {" "}
              <time dateTime={c.verified_at} className="text-muted-foreground">
                {whenShort(c.verified_at)}
              </time>
            </>
          )}
        </p>
      )}

      {lost !== null && (
        // A loss report: weight and an ink bar, never a safety colour.
        <div className="grid gap-1 rounded-xl border-l-4 border-l-foreground bg-tile px-3.5 py-2.5 text-sm">
          <p className="font-semibold">
            <span>{copy.isolations.lostBy} </span>
            <ActorName id={lost.by} />{" "}
            <time dateTime={lost.at} className="font-normal text-muted-foreground">
              {whenShort(lost.at)}
            </time>
          </p>
          <p>
            <span className="text-muted-foreground">{copy.isolations.lostReason}: </span>
            {lost.reason}
          </p>
        </div>
      )}

      <div className="grid gap-1 text-sm">
        <p className="text-muted-foreground">{copy.isolations.joined}</p>
        {c.joined.length === 0 ? (
          <p>{copy.isolations.noneJoined}</p>
        ) : (
          <p className="flex flex-wrap gap-2">
            {c.joined.map((permit) => (
              <Link key={permit} to={paths.permit(site, permit)} className="rounded-[10px] outline-none focus-visible:ring-[3px] focus-visible:ring-ring">
                <IdPill id={permit} />
              </Link>
            ))}
          </p>
        )}
      </div>

      {(canVerify || canRemove) && (
        <div className="grid gap-2">
          {canVerify && (
            <Button type="button" className="h-11 w-full font-bold md:h-10" onClick={verify}>
              {copy.isolations.verify(c.id)}
            </Button>
          )}
          {canRemove && (
            <>
              <Button type="button" variant="outline" className="h-11 w-full font-bold md:h-10" onClick={remove}>
                {copy.isolations.remove(c.id)}
              </Button>
              <p className="text-xs text-muted-foreground">{copy.isolations.removeHint}</p>
            </>
          )}
        </div>
      )}
      {/* Mounted while listed (also once lost) so a report's signing and outcome survive the refetch. */}
      {member && <ReportLost site={site} certificate={c.id} available={reportable(c)} />}

      {last !== null && (
        <div aria-live="polite">
          <h4 className="sr-only">{copy.isolations.lastOutcome}</h4>
          <Outcome event={last} />
        </div>
      )}
      {dialog}
    </Card>
  );
}
