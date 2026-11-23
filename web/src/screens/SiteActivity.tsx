// "Today on site": the latest changes in the site log, in the plain words
// the permit history uses, each with the actor's initials. Display only.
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
import { useMembers, type MemberView } from "../api/queries";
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
  /** What happened. */
  text: string;
  /** Who did it (an actor id, never shown), or null for the site itself. */
  actor: string | null;
}

/** The event in plain words (the permit history's, where it has them). */
function describe(e: EventBody, members: readonly MemberView[] | undefined): Line {
  const by = (e as { by?: unknown }).by;
  const actor = typeof by === "string" ? by : null;
  switch (e.kind) {
    case "permit_created":
      return { text: `${copy.history.created} · ${e.permit}`, actor };
    case "permit_transitioned":
      return { text: `${copy.history.transition(e.transition.name)} · ${e.permit}`, actor };
    case "control_confirmed":
      return { text: `${copy.history.control(e.control)} · ${e.permit}`, actor };
    case "permit_overridden":
      return { text: `${copy.history.overridden(e.category, e.duration_minutes)} · ${e.permit}`, actor };
    case "ticked":
      return { text: `${copy.history.ticked} · ${e.changed.join(", ")}`, actor: null };
    case "area_closed":
      return { text: copy.activity.areaClosed(e.label), actor };
    case "area_reopened":
      return { text: copy.activity.areaReopened(e.area), actor };
    case "role_granted":
      return { text: copy.activity.roleGranted(roleLabel(e.role), actorLabel(members, e.actor)), actor };
    case "role_revoked":
      return { text: copy.activity.roleRevoked(roleLabel(e.role), actorLabel(members, e.actor)), actor };
    case "packs_activated":
      return { text: copy.activity.packsActivated, actor };
    case "site_created":
      return { text: copy.activity.siteCreated, actor: null };
    default:
      return { text: copy.activity.other, actor };
  }
}

/** Never throws: a known kind with an unexpected body gets the neutral sentence. */
function line(e: EventBody, members: readonly MemberView[] | undefined): Line {
  try {
    return describe(e, members);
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
  // Names are not guessed: the list waits for the members (a failed member
  // list names everyone "Someone").
  if (events.data === undefined || members.isPending) return <Quiet>{copy.activity.loading}</Quiet>;

  const rows = events.data.filter(shown).slice(-limit).reverse();
  if (rows.length === 0) return <Quiet>{copy.activity.none}</Quiet>;

  return (
    <ul className="px-5">
      {rows.map((row) => {
        const { text, actor } = line(row.event, members.data);
        const name = actor === null ? null : actorLabel(members.data, actor);
        return (
          <li key={row.seq} className="flex items-center gap-3 border-t border-hairline py-3 first:border-t-0">
            <Avatar actor={actor} name={name ?? ""} />
            <div className="grid min-w-0 gap-0.5">
              <p className="text-sm font-bold break-words">{text}</p>
              <p className="text-xs text-muted-foreground">
                {name !== null && <>{name} · </>}
                <time dateTime={row.recorded_at}>{whenShort(row.recorded_at)}</time>
              </p>
            </div>
          </li>
        );
      })}
    </ul>
  );
}
