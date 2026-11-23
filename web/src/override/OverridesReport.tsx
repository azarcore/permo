// The overrides report: every emergency override on the site, current and
// past, newest first, exactly as the server reports them (whether one is
// in effect is the server's `active`). Site admins and area authorities
// only: the nav hides it from other roles, and the server's 403 is shown as
// "not available for your role".

import { useMemo } from "react";
import { Link, useParams } from "react-router";

import { ApiError, userMessage } from "../api/client";
import { useOverrides, type OverrideReportRow } from "../api/queries";
import { paths } from "../app/paths";
import { copy } from "../copy";
import { ActorName } from "../people/ActorName";
import { whenShort } from "../permits/format";

/** Newest first by `signed_at` (an unparseable time sorts last). */
function newestFirst(rows: readonly OverrideReportRow[]): OverrideReportRow[] {
  const t = (r: OverrideReportRow) => {
    const ms = Date.parse(r.signed_at);
    return Number.isNaN(ms) ? -Infinity : ms;
  };
  return [...rows].sort((a, b) => t(b) - t(a));
}

export function OverridesReport() {
  const { site = "" } = useParams();
  const overrides = useOverrides(site);
  const rows = useMemo(() => newestFirst(overrides.data ?? []), [overrides.data]);
  const forbidden = overrides.error instanceof ApiError && overrides.error.status === 403;

  return (
    <section className="screen overrides" aria-labelledby="overrides-title">
      <h1 id="overrides-title">{copy.overrides.title}</h1>

      {overrides.isPending && <p className="muted">{copy.overrides.loading}</p>}
      {forbidden && <p className="notice">{copy.overrides.forbidden}</p>}
      {overrides.isError && !forbidden && (
        <div className="notice notice--error" role="alert">
          <span className="notice__icon" aria-hidden="true">
            !
          </span>
          <div>
            <p>{userMessage(overrides.error)}</p>
            <button type="button" className="button" onClick={() => void overrides.refetch()}>
              {copy.errors.retry}
            </button>
          </div>
        </div>
      )}

      {overrides.isSuccess && (
        <>
          <p className="muted">{copy.overrides.intro}</p>
          {rows.length === 0 ? (
            <p className="muted">{copy.overrides.none}</p>
          ) : (
            <div className="table-wrap">
              <table className="table overrides__table" aria-label={copy.overrides.tableLabel}>
                <thead>
                  <tr>
                    <th scope="col">{copy.overrides.colPermit}</th>
                    <th scope="col">{copy.overrides.colBy}</th>
                    <th scope="col">{copy.overrides.colReason}</th>
                    <th scope="col">{copy.overrides.colCategory}</th>
                    <th scope="col">{copy.overrides.colSignedAt}</th>
                    <th scope="col">{copy.overrides.colExpires}</th>
                    <th scope="col">{copy.overrides.colActive}</th>
                  </tr>
                </thead>
                <tbody>
                  {rows.map((r) => (
                    <tr key={`${r.permit}-${r.signed_at}`} className={r.active ? "overrides__row--active" : undefined}>
                      <td>
                        <Link className="mono" to={paths.permit(site, r.permit)}>
                          {r.permit}
                        </Link>
                      </td>
                      <td>
                        <ActorName id={r.by} />
                      </td>
                      <td className="overrides__reason">{r.reason}</td>
                      <td>{r.category}</td>
                      <td>
                        <time dateTime={r.signed_at}>{whenShort(r.signed_at)}</time>
                      </td>
                      <td>
                        <time dateTime={r.expires_at}>{whenShort(r.expires_at)}</time>
                      </td>
                      <td>
                        {r.active ? (
                          <span className="emergency-badge">
                            <span aria-hidden="true">! </span>
                            {copy.overrides.active}
                          </span>
                        ) : (
                          copy.overrides.ended
                        )}
                      </td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          )}
        </>
      )}
    </section>
  );
}
