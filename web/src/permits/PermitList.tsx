// The site's permits, live (the stream invalidates the list): id, type,
// holder name and state, filtered by open / closed. The form for a new
// permit opens here.

import { useState } from "react";
import { Link, useParams, useSearchParams } from "react-router";

import { userMessage } from "../api/client";
import { usePermits } from "../api/queries";
import { paths } from "../app/paths";
import { copy, localName, stateName } from "../copy";
import { ActorName } from "../people/ActorName";
import { CreatePermit } from "./CreatePermit";

/** States after which a permit is over (it no longer blocks anything). */
const CLOSED_STATES: ReadonlySet<string> = new Set(["closed", "rejected", "cancelled"]);

type Group = "open" | "closed" | "all";
const GROUPS: readonly Group[] = ["open", "closed", "all"];

function groupOf(value: string | null): Group {
  return GROUPS.find((g) => g === value) ?? "open";
}

export function PermitList() {
  const { site = "" } = useParams();
  const [params, setParams] = useSearchParams();
  const permits = usePermits(site);
  const [creating, setCreating] = useState(false);
  const group = groupOf(params.get("show"));

  const shown = (permits.data ?? []).filter((p) =>
    group === "all" ? true : (group === "closed") === CLOSED_STATES.has(p.state),
  );

  return (
    <section className="screen permits" aria-labelledby="permits-title">
      <header className="permits__header">
        <div>
          <h1 id="permits-title">{copy.permits.title}</h1>
          <p className="muted">{copy.permits.intro}</p>
        </div>
        <button
          type="button"
          className="button button--primary"
          aria-expanded={creating}
          onClick={() => setCreating((c) => !c)}
        >
          {creating ? copy.permits.hideNew : copy.permits.newPermit}
        </button>
      </header>

      {creating && (
        <div className="permit__section">
          <CreatePermit site={site} />
        </div>
      )}

      <fieldset className="permits__filter">
        <legend>{copy.permits.show}</legend>
        {GROUPS.map((g) => (
          <label key={g} className="radio">
            <input
              type="radio"
              name="permit-group"
              checked={group === g}
              onChange={() =>
                setParams(
                  (prev) => {
                    const next = new URLSearchParams(prev);
                    if (g === "open") next.delete("show");
                    else next.set("show", g);
                    return next;
                  },
                  { replace: true },
                )
              }
            />
            {copy.permits[g]}
          </label>
        ))}
      </fieldset>

      {permits.isPending && <p className="muted">{copy.permits.loading}</p>}
      {permits.isError && (
        <div className="notice notice--error" role="alert">
          <span className="notice__icon" aria-hidden="true">
            !
          </span>
          <div>
            <p>{userMessage(permits.error)}</p>
            <button type="button" className="button" onClick={() => void permits.refetch()}>
              {copy.errors.retry}
            </button>
          </div>
        </div>
      )}
      {permits.data !== undefined &&
        (shown.length === 0 ? (
          <p className="muted">{copy.permits.none}</p>
        ) : (
          <div className="table-wrap">
            <table className="permits__table">
              <caption className="visually-hidden">{copy.permits.listLabel}</caption>
              <thead>
                <tr>
                  <th scope="col">{copy.permits.colId}</th>
                  <th scope="col">{copy.permits.colType}</th>
                  <th scope="col">{copy.permits.colHolder}</th>
                  <th scope="col">{copy.permits.colState}</th>
                </tr>
              </thead>
              <tbody>
                {shown.map((p) => (
                  <tr key={p.id}>
                    <td>
                      <Link className="mono" to={paths.permit(site, p.id)}>
                        {p.id}
                      </Link>
                    </td>
                    <td>{localName(p.permit_type)}</td>
                    <td>
                      <ActorName id={p.holder} />
                    </td>
                    <td>{stateName(p.state)}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        ))}
    </section>
  );
}
