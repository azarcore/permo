// The Overview's sentences and avatars: pure functions of server data. The
// map summary counts the server's verdicts only while they are current;
// otherwise it says so and never shows a count.

import type { Verdict } from "../api/queries";
import { copy } from "../copy";

const WORDS = ["One", "Two", "Three", "Four", "Five", "Six", "Seven", "Eight", "Nine"];

/** The hero's headline; `waiting` is null while the permits load. */
export function overviewHeadline(waiting: number | null): string {
  if (waiting === null) return copy.overview.loadingHeadline;
  if (waiting <= 0) return copy.overview.nothingWaits;
  return copy.overview.permitsWaiting(WORDS[waiting - 1] ?? String(waiting), waiting);
}

/** A work type's name mid-sentence: "Hot work" → "hot work"; "LPG work" stays. */
function midSentence(name: string): string {
  return /^[A-Z][a-z]/.test(name) ? name.charAt(0).toLowerCase() + name.slice(1) : name;
}

/**
 * "Right now, hot work is allowed in k of n spaces.": k counts the server's
 * green and conditional verdicts among `roomIds`. Not current, or no
 * verdicts yet: "The map is not current."
 */
export function mapSummary(
  workTypeName: string,
  verdicts: ReadonlyMap<string, Verdict>,
  roomIds: readonly string[],
  current: boolean,
): string {
  if (!current || verdicts.size === 0) return copy.overview.mapNotCurrent;
  const allowed = roomIds.filter((id) => {
    const v: string | undefined = verdicts.get(id);
    return v === "green" || v === "conditional";
  }).length;
  return copy.overview.mapAllowed(midSentence(workTypeName), allowed, roomIds.length);
}

/** "Monday, 23 November" (local date). */
export function heroDate(now: Date): string {
  const weekday = now.toLocaleDateString("en-GB", { weekday: "long" });
  const date = now.toLocaleDateString("en-GB", { day: "numeric", month: "long" });
  return `${weekday}, ${date}`;
}

/** Avatar colours: violet, sky, indigo, fuchsia, slate (never a safety colour). */
export const AVATAR_PALETTE = ["#8B5CF6", "#0EA5E9", "#6366F1", "#D946EF", "#64748B"] as const;

/** A colour from the palette, fixed per actor id (FNV-1a hash). */
export function avatarColour(actor: string): (typeof AVATAR_PALETTE)[number] {
  let h = 0x811c9dc5;
  for (let i = 0; i < actor.length; i++) {
    h ^= actor.charCodeAt(i);
    h = Math.imul(h, 0x01000193);
  }
  return AVATAR_PALETTE[(h >>> 0) % AVATAR_PALETTE.length] ?? AVATAR_PALETTE[4];
}

/** "Ana Reyes" → "AR", "Olga" → "OL"; "?" for no name. */
export function initials(name: string): string {
  const words = name.trim().split(/\s+/).filter((w) => w !== "");
  const first = words[0];
  if (first === undefined) return "?";
  const last = words[words.length - 1] ?? first;
  const pair = words.length === 1 ? [...first].slice(0, 2).join("") : `${[...first][0] ?? ""}${[...last][0] ?? ""}`;
  return pair.toUpperCase();
}
