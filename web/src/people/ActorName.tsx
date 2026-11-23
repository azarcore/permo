// An actor as people know them: the member's display name from
// `/members` (names come from the store, never from events), else the
// neutral word "Someone" (never a raw id). Nothing is shown while the
// member list is still loading, so the fallback never flashes. The raw id is
// never shown, not even as a tooltip.

import { useParams } from "react-router";

import { useMembers, type MemberView } from "../api/queries";
import { copy } from "../copy";

/** The member's name, else "Someone". */
export function actorLabel(members: readonly MemberView[] | undefined, id: string): string {
  const name = members?.find((m) => m.actor === id)?.name;
  return name !== undefined && name !== null && name !== "" ? name : copy.answer.someone;
}

export function ActorName({ id }: { id: string }) {
  const { site = "" } = useParams();
  const members = useMembers(site);
  if (members.isPending) return null;
  return <span>{actorLabel(members.data, id)}</span>;
}
