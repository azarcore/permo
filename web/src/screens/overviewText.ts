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
 * green and conditional verdicts among `roomIds`. Not current, no
 * verdicts yet, or no rooms (the model not loaded): "The map is not
 * current.", never "0 of 0".
 */
export function mapSummary(
  workTypeName: string,
  verdicts: ReadonlyMap<string, Verdict>,
  roomIds: readonly string[],
  current: boolean,
): string {
  if (!current || verdicts.size === 0 || roomIds.length === 0) return copy.overview.mapNotCurrent;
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

/**
 * Avatar colours: violet, sky, indigo, fuchsia, slate (never a safety
 * colour), each dark enough for white initials (at least 4.5:1).
 */
export const AVATAR_PALETTE = ["#7C3AED", "#0369A1", "#4F46E5", "#A21CAF", "#475569"] as const;

/** A colour from the palette, fixed per actor id (FNV-1a hash). */
export function avatarColour(actor: string): (typeof AVATAR_PALETTE)[number] {
  let h = 0x811c9dc5;
  for (let i = 0; i < actor.length; i++) {
    h ^= actor.charCodeAt(i);
    h = Math.imul(h, 0x01000193);
  }
  return AVATAR_PALETTE[(h >>> 0) % AVATAR_PALETTE.length] ?? AVATAR_PALETTE[4];
}

/**
 * Initials in letters only: the first letter of the first word and of the
 * next word that has a letter ("Alice (requester)" → "AR"); one word, one
 * letter ("Olga" → "O"); "?" for no letters at all.
 */
export function initials(name: string): string {
  const words = name
    .split(/\s+/)
    .map((w) => w.replace(/[^\p{L}]/gu, ""))
    .filter((w) => w !== "");
  const letters = words.slice(0, 2).map((w) => [...w][0] ?? "");
  return letters.length === 0 ? "?" : letters.join("").toUpperCase();
}
