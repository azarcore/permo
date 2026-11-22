// An actor as people know them: the member's display name from
// `/members` (names come from the store, never from events), else a short
// form of the opaque id. The full id is always available as a tooltip.

import { useParams } from "react-router";

import { useMembers, type MemberView } from "../api/queries";

const SHORT_ID = 8;

/** The first characters of a long opaque id ("0f3c9a7e…"); short ids as they are. */
export function shortId(id: string): string {
  return id.length > SHORT_ID + 4 ? `${id.slice(0, SHORT_ID)}…` : id;
}

/** The member's name, else the short id. */
export function actorLabel(members: readonly MemberView[] | undefined, id: string): string {
  const name = members?.find((m) => m.actor === id)?.name;
  return name !== undefined && name !== null && name !== "" ? name : shortId(id);
}

export function ActorName({ id }: { id: string }) {
  const { site = "" } = useParams();
  const members = useMembers(site);
  return <span title={id}>{actorLabel(members.data, id)}</span>;
}
