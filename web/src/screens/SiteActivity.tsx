// "Today on site": the latest changes in the site log, one sentence each
// ("Ana Reyes approved P-1", "Olga tried to approve P-1 — refused", "The
// site clock updated GAS-1"), with the actor's initials and the time.
// Display only. An area is named by its label (closed and reopened alike),
// else by its id.
//
// Bounded: one read starts WINDOW events before the site's head seq (from
// `GET /api/sites/{site}`) and reads forward (at most MAX_PAGES pages, if
// the head seq is stale). Checks (`check_recorded`) are questions, not
// changes, and a clock tick that changed nothing is noise: neither is shown.
// An actor is named from the member list, else "Someone"; an event this
// client has no words for gets a neutral sentence. Never a raw actor id.

import { useQuery } from "@tanstack/react-query";
import { ClockIcon } from "lucide-react";

import { api, apiPath, userMessage } from "../api/client";
import type { EventBody } from "../api/events";
import { keys } from "../api/keys";
import { useAreas, useMembers } from "../api/queries";
import { useSite } from "../api/sites";
import { ErrorNotice } from "../app/Notice";
import { copy, roleLabel } from "../copy";
import { actorLabel } from "../people/ActorName";
import { whenShort } from "../permits/format";
import { avatarColour, AVATAR_PALETTE, initials } from "./overviewText";

/** Events read before the head seq. */
export const ACTIVITY_WINDOW = 50;
const PAGE = 500;
const MAX_PAGES = 4;

interface EventRow {
  seq: number;
  kind: string;
  recorded_at: string;
  event: EventBody;
}

function useSiteEvents(site: string) {
  const siteQuery = useSite(site);
  const head = siteQuery.data?.seq;
  const events = useQuery({
    queryKey: keys.siteEvents(site),
    enabled: head !== undefined,
    queryFn: async ({ signal }) => {
      let from = Math.max(0, (head ?? 0) - ACTIVITY_WINDOW);
      const rows: EventRow[] = [];
      for (let i = 0; i < MAX_PAGES; i++) {
        const page = await api.get<EventRow[]>(
          `${apiPath`/api/sites/${site}/events`}?from=${from}&limit=${PAGE}`,
          { signal },
        );
        rows.push(...page);
        const last = page[page.length - 1];
        if (page.length < PAGE || last === undefined) break;
        from = last.seq + 1;
      }
      return rows;
    },
  });
  return { siteQuery, events };
}

/** Whether an event is a change worth listing. */
function shown(row: EventRow): boolean {
  const e = row.event as { kind?: unknown; changed?: unknown };
  if (e.kind === "check_recorded") return false;
  if (e.kind === "ticked") return Array.isArray(e.changed) && e.changed.length > 0;
  return true;
}

interface Line {
  /** What happened, as one sentence. */
  text: string;
  /** Who did it (an actor id, never shown), or null for the site itself. */
  actor: string | null;
}

type Verbs = readonly [done: string, tried: string];

/** "<Name> approved P-1", or "<Name> tried to approve P-1 — refused". */
function sentence(who: string, verbs: Verbs, what: string, refused: boolean): string {
  return refused ? copy.activity.tried(who, verbs[1], what) : copy.activity.did(who, verbs[0], what);
}

/** A control kind in words: "fire-watch" → "fire watch". */
const controlWords = (kind: string) => kind.replace(/[-_]+/g, " ");

/** Names actors ("Someone" when unknown) and areas (their label, else the id). */
interface Namer {
  name(actor: string): string;
  area(id: string): string;
}

/** The event as one sentence. */
function describe(e: EventBody, { name, area }: Namer): Line {
  const by = (e as { by?: unknown }).by;
  const actor = typeof by === "string" ? by : null;
  const who = actor === null ? copy.answer.someone : name(actor);
  const refused = "outcome" in e && e.outcome.result === "error";
  const lower = (n: string) => (n === copy.answer.someone ? copy.activity.someoneLower : n);
  const verbs = copy.activity.permitVerbs;
  const iso = copy.activity.isolation;
  switch (e.kind) {
    case "permit_created":
      return { text: sentence(who, verbs.create ?? copy.activity.changedPermit, e.permit, refused), actor };
    case "permit_transitioned":
      return {
        text: sentence(who, verbs[e.transition.name] ?? copy.activity.changedPermit, e.permit, refused),
        actor,
      };
    case "control_confirmed":
      return { text: sentence(who, copy.activity.confirmed(controlWords(e.control)), e.permit, refused), actor };
    case "permit_overridden":
      return { text: sentence(who, verbs.override ?? copy.activity.changedPermit, e.permit, refused), actor };
    case "ticked":
      // A tick's outcome is "ok" (the server says no more): which permits it changed.
      return { text: copy.activity.clockUpdated(e.changed.join(", ")), actor: null };
    case "area_closed":
      return { text: sentence(who, copy.activity.closedArea, e.label, refused), actor };
    case "area_reopened":
      return { text: sentence(who, copy.activity.reopenedArea, area(e.area), refused), actor };
    case "role_granted":
      return {
        text: (refused ? copy.activity.roleGrantRefused : copy.activity.roleGranted)(who, roleLabel(e.role), lower(name(e.actor))),
        actor,
      };
    case "role_revoked":
      return {
        text: (refused ? copy.activity.roleRevokeRefused : copy.activity.roleRevoked)(who, roleLabel(e.role), lower(name(e.actor))),
        actor,
      };
    case "packs_activated":
      return { text: sentence(who, copy.activity.activatedPacks, copy.activity.rulePacks, refused), actor };
    case "site_created":
      return { text: copy.activity.siteCreated, actor: null };
    case "engine_upgraded":
      return { text: copy.activity.engineUpgraded, actor: null };
    case "system_defined":
      return { text: sentence(who, copy.activity.definedSystem, e.system.name, refused), actor };
    case "system_retired":
      return { text: sentence(who, copy.activity.retiredSystem, e.system, refused), actor };
    case "isolation_planned":
      return { text: sentence(who, copy.activity.plannedIsolation, iso(e.certificate), refused), actor };
    case "point_locked":
      return { text: sentence(who, copy.activity.lockedPoint(e.point), iso(e.certificate), refused), actor };
    case "isolation_verified":
      return { text: sentence(who, copy.activity.verifiedIsolation, iso(e.certificate), refused), actor };
    case "isolation_joined":
      return { text: sentence(who, copy.activity.joinedIsolation(e.permit), iso(e.certificate), refused), actor };
    case "isolation_left":
      return { text: sentence(who, copy.activity.leftIsolation(e.permit), iso(e.certificate), refused), actor };
    case "isolation_removed":
      return { text: sentence(who, copy.activity.removedIsolation, iso(e.certificate), refused), actor };
    case "isolation_lost":
      return { text: sentence(who, copy.activity.reportedLost, iso(e.certificate), refused), actor };
    default:
      return { text: copy.activity.other, actor };
  }
}

/** Never throws: a known kind with an unexpected body gets the neutral sentence. */
function line(e: EventBody, namer: Namer): Line {
  try {
    return describe(e, namer);
  } catch {
    const by = (e as { by?: unknown }).by;
    return { text: copy.activity.other, actor: typeof by === "string" ? by : null };
  }
}

function Avatar({ actor, name }: { actor: string | null; name: string }) {
  const colour = actor === null ? AVATAR_PALETTE[4] : avatarColour(actor);
  return (
    <span
      aria-hidden="true"
      data-avatar={colour}
      style={{ backgroundColor: colour }}
      className="grid size-[1.875rem] shrink-0 place-items-center rounded-full text-xs font-extrabold text-white"
    >
      {actor === null ? <ClockIcon className="size-3.5" /> : initials(name === copy.answer.someone ? "" : name)}
    </span>
  );
}

function Quiet({ children }: { children: string }) {
  return <p className="px-5 py-8 text-center text-sm text-muted-foreground">{children}</p>;
}

export function SiteActivity({ site, limit = 6 }: { site: string; limit?: number }) {
  const { siteQuery, events } = useSiteEvents(site);
  const members = useMembers(site);
  const areas = useAreas(site);

  if (siteQuery.isError && siteQuery.data === undefined) {
    return (
      <div className="p-4">
        <ErrorNotice message={userMessage(siteQuery.error)} onRetry={() => void siteQuery.refetch()} />
      </div>
    );
  }
  if (events.isError && events.data === undefined) {
    return (
      <div className="p-4">
        <ErrorNotice message={userMessage(events.error)} onRetry={() => void events.refetch()} />
      </div>
    );
  }
  // Names are not guessed: the list waits for the members and the areas (a
  // failed member list names everyone "Someone"; a failed area list, ids).
  if (events.data === undefined || members.isPending || areas.isPending) return <Quiet>{copy.activity.loading}</Quiet>;

  const rows = events.data.filter(shown).slice(-limit).reverse();
  if (rows.length === 0) return <Quiet>{copy.activity.none}</Quiet>;

  return (
    <ul className="px-5">
      {rows.map((row) => {
        const { text, actor } = line(row.event, {
          name: (id) => actorLabel(members.data, id),
          area: (id) => areas.data?.find((a) => a.area === id)?.label ?? id,
        });
        const name = actor === null ? null : actorLabel(members.data, actor);
        return (
          <li key={row.seq} className="flex items-center gap-3 border-t border-hairline py-3 first:border-t-0">
            <Avatar actor={actor} name={name ?? ""} />
            <div className="grid min-w-0 gap-0.5">
              <p className="text-sm font-bold break-words">{text}</p>
              <p className="text-xs text-muted-foreground">
                <time dateTime={row.recorded_at}>{whenShort(row.recorded_at)}</time>
              </p>
            </div>
          </li>
        );
      })}
    </ul>
  );
}
