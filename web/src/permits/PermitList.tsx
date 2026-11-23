// The site's permits, live (the stream invalidates the list), as rows: id
// block, title, state with its side mark, and window; the open ones first.
// Filtered by open / closed. The form for a new permit opens here.

import { useState } from "react";
import { Link, useParams, useSearchParams } from "react-router";

import { userMessage } from "../api/client";
import { useCatalog, useModel, usePermits } from "../api/queries";
import { ErrorNotice } from "../app/ErrorNotice";
import { paths } from "../app/paths";
import { roomsOverlapping } from "../map/plan";
import { copy, localName, stateName } from "../copy";
import { CreatePermit } from "./CreatePermit";
import { whenShort } from "./format";
import { lifecycle, permitTitle } from "./lifecycle";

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

  const catalog = useCatalog(site);
  const model = useModel(site);
  const spaces = model.data?.spaces ?? [];

  const shown = (permits.data ?? [])
    .filter((p) => (group === "all" ? true : (group === "closed") === CLOSED_STATES.has(p.state)))
    // Open permits first; the server's order within each group.
    .map((p, i) => ({ p, i }))
    .sort((a, b) => Number(CLOSED_STATES.has(a.p.state)) - Number(CLOSED_STATES.has(b.p.state)) || a.i - b.i)
    .map(({ p }) => p);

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
        <ErrorNotice message={userMessage(permits.error)} onRetry={() => void permits.refetch()} />
      )}
      {permits.data !== undefined &&
        (shown.length === 0 ? (
          <p className="muted">{copy.permits.none}</p>
        ) : (
          <ul className="plist" aria-label={copy.permits.listLabel}>
            {shown.map((p) => {
              const { mark } = lifecycle(p.state);
              const workTypeName =
                catalog.data?.work_types.find((w) => w.id === p.work_type)?.name ?? localName(p.work_type);
              const title = permitTitle(workTypeName, roomsOverlapping(p.volume, spaces), p.id);
              const end = p.window.end;
              return (
                <li key={p.id} className="plist__row">
                  <Link className="plist__id mono" to={paths.permit(site, p.id)}>
                    {p.id}
                  </Link>
                  <span className="plist__title">{title}</span>
                  <span className={`plist__state${mark === null ? "" : " plist__state--marked"}`}>
                    {stateName(p.state)}
                  </span>
                  <span className="plist__window muted small">
                    {end == null
                      ? copy.permits.windowFrom(whenShort(p.window.start))
                      : copy.permits.windowText(whenShort(p.window.start), whenShort(end))}
                  </span>
                </li>
              );
            })}
          </ul>
        ))}
    </section>
  );
}
