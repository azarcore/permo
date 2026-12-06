// TanStack Query keys for site data. Every site key is `[name, site, ...]`,
// so `forSite(site)` matches all of a site's queries and a shorter key is a
// prefix of the longer ones (`permits(site)` also matches `permit(site, id)`).
// Live updates invalidate by these keys; screens build their queries on them.

import type { Query } from "@tanstack/react-query";

export interface VerdictMapParams {
  workType: string;
  start: string;
  end?: string;
}

export const keys = {
  /** The caller's site list (not site data). */
  sites: () => ["sites"] as const,
  site: (site: string) => ["site", site] as const,
  model: (site: string) => ["model", site] as const,
  catalog: (site: string) => ["catalog", site] as const,
  members: (site: string) => ["members", site] as const,
  areas: (site: string) => ["areas", site] as const,
  overrides: (site: string) => ["overrides", site] as const,
  /** Systems and isolation certificates (`GET /isolations`). */
  isolations: (site: string) => ["isolations", site] as const,
  /** Gases, every leaf space's air, gas tests and reports (`GET /gas`). */
  gas: (site: string) => ["gas", site] as const,
  /** Everyone's roles (usable or not) and training records (`GET /people`). */
  people: (site: string) => ["people", site] as const,
  /** The statements a signature names, from the site's active packs. */
  statements: (site: string) => ["statements", site] as const,
  permits: (site: string) => ["permits", site] as const,
  permit: (site: string, permit: string) => ["permits", site, permit] as const,
  /** Under `permit(site, permit)`, so whatever refreshes the permit refreshes it too. */
  permitHistory: (site: string, permit: string) => ["permits", site, permit, "history"] as const,
  /** The latest events of the site log (the Overview's "Today on site"). */
  siteEvents: (site: string) => ["site-events", site] as const,
  /** Without `params`: every verdict map of the site (for invalidation). */
  verdictMap: (site: string, params?: VerdictMapParams) =>
    params === undefined
      ? (["verdict-map", site] as const)
      : (["verdict-map", site, params.workType, params.start, params.end ?? null] as const),
};

/** Matches every query holding data of `site`. */
export function forSite(site: string): (query: Query) => boolean {
  return (query) => query.queryKey.length >= 2 && query.queryKey[1] === site;
}
