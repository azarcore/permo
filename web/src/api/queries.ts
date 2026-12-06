// Shared server-data hooks for the site screens, all keyed by keys.ts so the
// live stream's invalidations reach them. The generated schema types shapes
// and decisions as opaque objects; the views here narrow them to the
// hand-written types in events.ts.

import { useQuery } from "@tanstack/react-query";

import { api, apiPath, type RequestOptions } from "./client";
import type { Decision, Shape } from "./events";
import { keys } from "./keys";
import type { components } from "./schema";

type Schemas = components["schemas"];

export type SpaceView = Omit<Schemas["SpaceView"], "shape"> & { shape: Shape };
export type SiteModelView = Omit<Schemas["SiteModelView"], "spaces"> & { spaces: SpaceView[] };
export type CatalogView = Schemas["CatalogView"];
export type WorkTypeView = Schemas["WorkTypeView"];
export type AreaView = Omit<Schemas["AreaView"], "volume"> & { volume: Shape };
export type PermitView = Omit<Schemas["PermitView"], "volume" | "last_decision"> & {
  volume: Shape;
  last_decision?: Decision | null;
};
export type SpaceVerdict = Omit<Schemas["SpaceVerdict"], "decision"> & { decision: Decision };
export type MemberView = Schemas["MemberView"];
export type OverrideReportRow = Schemas["OverrideReportRow"];
export type StatementView = Schemas["StatementView"];
export type Verdict = Decision["verdict"];
export type IsolationsView = Schemas["IsolationsView"];
export type SystemView = Schemas["SystemView"];
export type CertificateView = Schemas["CertificateView"];
export type PermitSystemView = Schemas["PermitSystemView"];
export type SystemNeed = Schemas["SystemNeed"];
export type SystemDefinition = Schemas["SystemDefinition"];
/**
 * `mark_floor`: whether the active gas pack marks floors (levels and the
 * site may be tested, competency design §5.4). The server does not send it
 * yet; absent reads as false, so floors are offered only once it does (or
 * when a floor already carries a marking in `spaces`).
 */
export type GasView = Schemas["GasView"] & { mark_floor?: boolean };
export type GasDefView = Schemas["GasDefView"];
export type GasTestView = Schemas["GasTestView"];
export type GasReportView = Schemas["GasReportView"];
export type SpaceAtmosphereView = Schemas["SpaceAtmosphereView"];
export type ControlEvidenceView = Schemas["ControlEvidenceView"];
export type PeopleView = Schemas["PeopleView"];
export type PersonView = Schemas["PersonView"];
export type CourseView = Schemas["CourseView"];
export type TrainingView = Schemas["TrainingView"];
export type TrainingState = Schemas["TrainingStateView"];
export type RefusalView = Schemas["RefusalView"];

/** The time selector's "now": resolved to the clock when the map is fetched. */
export const NOW = "now";

/** When the time is "now", the map is re-fetched at least this often (plus on every tick). */
export const NOW_REFRESH_MS = 60_000;

/** RFC 3339 in UTC with a `Z` and whole seconds, as the server expects. */
export function toRfc3339(t: Date | number): string {
  return new Date(t).toISOString().replace(/\.\d{3}Z$/, "Z");
}

const site = (s: string) => apiPath`/api/sites/${s}`;

function get<T>(path: string, opts: RequestOptions) {
  return api.get<T>(path, opts);
}

/**
 * The site model and catalog change only with the site's packs; they are
 * kept until an event of the site invalidates them (the live provider does,
 * on reconnect and on pack changes), so screens reopen without a refetch.
 */
const UNTIL_INVALIDATED = { staleTime: Infinity, gcTime: 24 * 60 * 60 * 1000 } as const;

export function useModel(s: string) {
  return useQuery({
    queryKey: keys.model(s),
    queryFn: ({ signal }) => get<SiteModelView>(`${site(s)}/model`, { signal }),
    ...UNTIL_INVALIDATED,
  });
}

/**
 * The site's name for the sidebar and the page eyebrows (spec §2a.2): the
 * model's name, or the site id while the model loads (or if it fails).
 */
export function useSiteName(s: string): string {
  return useModel(s).data?.name ?? s;
}

export function useCatalog(s: string) {
  return useQuery({
    queryKey: keys.catalog(s),
    queryFn: ({ signal }) => get<CatalogView>(`${site(s)}/catalog`, { signal }),
    ...UNTIL_INVALIDATED,
  });
}

export function useAreas(s: string) {
  return useQuery({
    queryKey: keys.areas(s),
    queryFn: ({ signal }) => get<AreaView[]>(`${site(s)}/areas`, { signal }),
  });
}

export function usePermits(s: string) {
  return useQuery({
    queryKey: keys.permits(s),
    queryFn: ({ signal }) => get<PermitView[]>(`${site(s)}/permits`, { signal }),
  });
}

export function usePermit(s: string, permit: string) {
  return useQuery({
    queryKey: keys.permit(s, permit),
    queryFn: ({ signal }) =>
      get<PermitView>(apiPath`/api/sites/${s}/permits/${permit}`, { signal }),
  });
}

export function useMembers(s: string) {
  return useQuery({
    queryKey: keys.members(s),
    queryFn: ({ signal }) => get<MemberView[]>(`${site(s)}/members`, { signal }),
  });
}

export function useOverrides(s: string) {
  return useQuery({
    queryKey: keys.overrides(s),
    queryFn: ({ signal }) => get<OverrideReportRow[]>(`${site(s)}/overrides`, { signal }),
  });
}

/**
 * The site's systems and isolation certificates. `enabled: false` leaves it
 * unfetched (a screen that has nothing to show from it).
 */
export function useIsolations(s: string, { enabled = true }: { enabled?: boolean } = {}) {
  return useQuery({
    queryKey: keys.isolations(s),
    queryFn: ({ signal }) => get<IsolationsView>(`${site(s)}/isolations`, { signal }),
    enabled,
  });
}

/**
 * The gases with their limits, every leaf space's air (never tested, clear,
 * expired or unsafe), and every gas test and report.
 */
export function useGas(s: string) {
  return useQuery({
    queryKey: keys.gas(s),
    queryFn: ({ signal }) => get<GasView>(`${site(s)}/gas`, { signal }),
  });
}

/**
 * The courses, and everyone's roles (usable or not) and training records.
 * Re-read every minute as well as on training events: a role stops being
 * usable when a course runs out, which no event says.
 */
export function usePeople(s: string, { enabled = true }: { enabled?: boolean } = {}) {
  return useQuery({
    queryKey: keys.people(s),
    queryFn: ({ signal }) => get<PeopleView>(`${site(s)}/people`, { signal }),
    enabled,
    refetchInterval: 60_000,
  });
}

/**
 * The statement each signed action names (pack changes invalidate it via
 * the live stream). Not cached across mounts: the signing dialog shows text
 * fetched after it opened.
 */
export function useStatements(s: string) {
  return useQuery({
    queryKey: keys.statements(s),
    queryFn: ({ signal }) => get<StatementView[]>(`${site(s)}/statements`, { signal }),
  });
}

/** The verdict-map URL; `start` "now" is resolved against `now`. */
export function verdictMapPath(
  s: string,
  workType: string,
  start: string,
  end: string | undefined,
  now: number,
): string {
  const query = new URLSearchParams({
    work_type: workType,
    start: start === NOW ? toRfc3339(now) : start,
  });
  // No end: the server's window is open-ended (anything from start on counts).
  if (end !== undefined) query.set("end", end);
  return `${site(s)}/verdict-map?${query.toString()}`;
}

/**
 * The server's decision for every space for `workType` over [start, end).
 * `start` is an RFC 3339 time or NOW; with NOW every fetch (each tick
 * event invalidates the map, and at least every minute) asks about the
 * moment it is sent. Without `end` the window is open-ended, as the
 * server reads it (the UI never invents a shorter window).
 * Disabled without a work type: its data must not be shown then.
 */
export function useVerdictMap(s: string, workType: string | undefined, start: string, end?: string) {
  const following = start === NOW;
  return useQuery({
    queryKey: keys.verdictMap(s, { workType: workType ?? "", start, end }),
    queryFn: ({ signal }) =>
      get<SpaceVerdict[]>(verdictMapPath(s, workType ?? "", start, end, Date.now()), { signal }),
    enabled: workType !== undefined && workType !== "",
    refetchInterval: following ? NOW_REFRESH_MS : false,
  });
}
