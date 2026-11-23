// Closing and reopening areas, on its own screen. Reachable by URL for
// everyone (the server checks); the controls show to those who may use them.

import { useParams } from "react-router";

import { isSafetyManager, useSite } from "../api/sites";
import { copy } from "../copy";
import { AreaControls } from "./AreaControls";

export function AreasScreen() {
  const { site = "" } = useParams();
  const siteQuery = useSite(site);
  const allowed = isSafetyManager(siteQuery.data?.roles_of_caller);
  return (
    <section className="screen areas-screen">
      {siteQuery.isPending ? (
        <p className="muted" role="status">
          {copy.areas.loading}
        </p>
      ) : allowed ? (
        <AreaControls site={site} />
      ) : (
        <>
          <h1>{copy.areas.title}</h1>
          <p className="muted">{copy.areas.notAllowed}</p>
        </>
      )}
    </section>
  );
}
