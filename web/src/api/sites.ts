// The caller's site list (`GET /api/sites`), shared by the picker and shell,
// and one site with the caller's roles there (`GET /api/sites/{site}`).

import { useQuery } from "@tanstack/react-query";

import { api, apiPath, type SiteListItem, type SiteView } from "./client";
import { keys } from "./keys";

export function useSites() {
  return useQuery({
    queryKey: keys.sites(),
    queryFn: ({ signal }) => api.get<SiteListItem[]>("/api/sites", { signal }),
  });
}

export function useSite(site: string) {
  return useQuery({
    queryKey: keys.site(site),
    queryFn: ({ signal }) => api.get<SiteView>(apiPath`/api/sites/${site}`, { signal }),
  });
}

/**
 * Roles that may read the overrides report and close or reopen areas. The
 * server has no capability flag for these, so screens use this to hide what
 * would be refused anyway — a convenience only: the server re-checks, and
 * its answer (a 403, a recorded refusal) is always shown.
 */
export const SAFETY_MANAGER_ROLES: readonly string[] = ["site-admin", "area-authority"];

/** True when the caller's roles at the site include a safety manager role. */
export function isSafetyManager(roles: readonly string[] | undefined): boolean {
  return (roles ?? []).some((r) => SAFETY_MANAGER_ROLES.includes(r));
}
