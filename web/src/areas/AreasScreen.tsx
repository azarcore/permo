// Closing and reopening areas, on its own screen. Reachable by URL for
// everyone (the server checks); the controls show to those who may use them.

import { useParams } from "react-router";

import { useSiteName } from "../api/queries";
import { isSafetyManager, useSite } from "../api/sites";
import { Notice } from "../app/Notice";
import { PageHeader } from "../app/PageHeader";
import { copy } from "../copy";
import { AreaControls } from "./AreaControls";

export function AreasScreen() {
  const { site = "" } = useParams();
  const siteQuery = useSite(site);
  const siteName = useSiteName(site);
  const allowed = isSafetyManager(siteQuery.data?.roles_of_caller);
  if (allowed) return <AreaControls site={site} />;
  return (
    // Not a "Closed areas" region: only the controls are (tests tell them apart).
    <div className="grid gap-6">
      <PageHeader help="areas" eyebrow={siteName} title={copy.areas.title} />
      <Notice>{copy.areas.notAllowed}</Notice>
    </div>
  );
}
