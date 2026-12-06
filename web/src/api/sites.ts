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

/**
 * Roles that may define and retire systems and plan, lock, verify and
 * remove isolations (the server allows site admins too). A convenience,
 * like the manager roles: the server re-checks every signed command.
 */
export const ISOLATION_AUTHORITY_ROLES: readonly string[] = ["isolation-authority", "site-admin"];

export function isIsolationAuthority(roles: readonly string[] | undefined): boolean {
  return (roles ?? []).some((r) => ISOLATION_AUTHORITY_ROLES.includes(r));
}

/**
 * Roles that may record a gas test (the server allows site admins too). A
 * convenience: the server re-checks every signed command.
 */
export const GAS_TESTER_ROLES: readonly string[] = ["gas-tester", "site-admin"];

export function isGasTester(roles: readonly string[] | undefined): boolean {
  return (roles ?? []).some((r) => GAS_TESTER_ROLES.includes(r));
}

/**
 * Roles that may record and withdraw training (by granted role, training
 * current or not). A convenience: the server re-checks every signed
 * command and never lets anyone record their own training.
 */
export const COMPETENCY_ASSESSOR_ROLES: readonly string[] = ["competency-assessor", "site-admin"];

export function isCompetencyAssessor(roles: readonly string[] | undefined): boolean {
  return (roles ?? []).some((r) => COMPETENCY_ASSESSOR_ROLES.includes(r));
}

/** True when the caller holds any role at the site (what reporting an isolation lost needs). */
export function hasSiteRole(roles: readonly string[] | undefined): boolean {
  return (roles ?? []).length > 0;
}
