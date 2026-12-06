// Reading the people view for display: training dates in words, each
// record's state re-derived with the client clock (the server judged it at
// fetch time; no event comes when a record runs out), a course's standing
// for one person, the default expiry of a new record, a training refusal in
// plain words, and the signed training actions' shared plumbing. Who is
// trained, and what is allowed, is the server's.

import { useQueryClient } from "@tanstack/react-query";
import { useCallback, useEffect, useState } from "react";

import type { EventBody, TrainingRefusal } from "../api/events";
import { keys } from "../api/keys";
import type { CourseView, PeopleView, PersonView, TrainingState, TrainingView } from "../api/queries";
import { copy } from "../copy";
import { useSignedAction, type SendSigned, type SignedResult } from "../sign/useSignedAction";

const DAY_MS = 24 * 60 * 60 * 1000;

/** Days before its last day from which a current record is expiring (as the server). */
export const EXPIRING_WITHIN_DAYS = 30;

const DATE = /^(\d{4})-(\d{2})-(\d{2})$/;

/** A `YYYY-MM-DD` day as ms at its 00:00 UTC; NaN when it cannot be read. */
function dayStart(date: string): number {
  const m = DATE.exec(date);
  if (m === null) return NaN;
  return Date.UTC(Number(m[1]), Number(m[2]) - 1, Number(m[3]));
}

function isoDay(ms: number): string {
  return new Date(ms).toISOString().slice(0, 10);
}

/** Today's date in UTC (`YYYY-MM-DD`), as the server reads days. */
export function todayUtc(now: number): string {
  return isoDay(now);
}

const MONTHS = [
  "January",
  "February",
  "March",
  "April",
  "May",
  "June",
  "July",
  "August",
  "September",
  "October",
  "November",
  "December",
];

/** "3 March 2026"; the text itself when it is not a `YYYY-MM-DD` day. */
export function dateLong(date: string): string {
  const m = DATE.exec(date);
  if (m === null) return date;
  return `${Number(m[3])} ${MONTHS[Number(m[2]) - 1] ?? m[2]} ${m[1]}`;
}

/** Whole days from today (UTC) to `date`: 0 on the day itself, negative after. */
export function daysUntil(date: string, now: number): number {
  return Math.round((dayStart(date) - dayStart(todayUtc(now))) / DAY_MS);
}

const SEVERITY: Record<string, number> = { current: 0, expiring: 1, expired: 2 };

/**
 * A record's state at `now`: withdrawn stays withdrawn; otherwise the worse
 * of the server's state and the client clock's (current through its last
 * day, expired from 00:00 UTC the day after; expiring when the last day is
 * within 30 days). An expiry that cannot be read is expired, and a state
 * this client does not know is never read as current.
 */
export function stateAt(record: TrainingView, now: number): TrainingState {
  if (record.state === "withdrawn" || record.withdrawn != null) return "withdrawn";
  const end = dayStart(record.expires_on);
  let local: TrainingState;
  if (Number.isNaN(end) || now >= end + DAY_MS) local = "expired";
  else if (daysUntil(record.expires_on, now) <= EXPIRING_WITHIN_DAYS) local = "expiring";
  else local = "current";
  const server = SEVERITY[record.state];
  if (server === undefined) return "expired";
  return (SEVERITY[local] ?? 2) >= server ? local : record.state;
}

export function isCurrent(state: TrainingState): boolean {
  return state === "current" || state === "expiring";
}

/** The day a withdrawn record was withdrawn, in words (UTC, as the server reads days). */
function withdrawnDay(record: TrainingView): string {
  const at = record.withdrawn == null ? NaN : Date.parse(record.withdrawn.at);
  return Number.isNaN(at) ? (record.withdrawn?.at ?? "") : dateLong(isoDay(at));
}

/** A record's state in words: "Current until …", "Expires in 3 days", "Expired on …", "Withdrawn on …". */
export function stateWords(record: TrainingView, now: number): string {
  const p = copy.people;
  switch (stateAt(record, now)) {
    case "current":
      return p.currentUntil(dateLong(record.expires_on));
    case "expiring":
      return p.expiresIn(Math.max(0, daysUntil(record.expires_on, now)));
    case "expired":
      return p.expiredOn(dateLong(record.expires_on));
    case "withdrawn":
      return p.withdrawnOn(withdrawnDay(record));
  }
}

/** Course id → its name, else the id. */
export function courseName(courses: readonly CourseView[] | undefined, id: string): string {
  return courses?.find((c) => c.id === id)?.name ?? id;
}

/** A course name mid-sentence: "Gas testing" → "gas testing". */
export function courseMid(name: string): string {
  return name.length > 1 && name[1] === name[1]?.toLowerCase() ? name[0]?.toLowerCase() + name.slice(1) : name;
}

export type CourseStanding =
  | { state: "current" | "expiring"; record: TrainingView }
  | { state: "expired" | "withdrawn"; record: TrainingView }
  | { state: "missing" };

/**
 * One person's standing in `course` at `now`: current (or expiring) when a
 * record of it counts, the one lasting longest; else the record that ran out
 * last (expired or withdrawn); else missing.
 */
export function courseStanding(person: PersonView, course: string, now: number): CourseStanding {
  const records = person.training.filter((r) => r.course === course);
  const byEnd = (a: TrainingView, b: TrainingView) => dayStart(b.expires_on) - dayStart(a.expires_on);
  const counting = records.filter((r) => isCurrent(stateAt(r, now))).sort(byEnd)[0];
  if (counting !== undefined) {
    return { state: stateAt(counting, now) as "current" | "expiring", record: counting };
  }
  const last = [...records].sort(byEnd)[0];
  if (last === undefined) return { state: "missing" };
  return { state: stateAt(last, now) as "expired" | "withdrawn", record: last };
}

/**
 * The courses a person's training is shown by on Me: every course they have
 * a record of, and every course missing for a role they hold, each once, in
 * the order the view lists the courses (unknown ids last).
 */
export function coursesOf(person: PersonView, courses: readonly CourseView[]): string[] {
  const ids = new Set<string>();
  for (const r of person.training) ids.add(r.course);
  for (const role of person.roles) for (const c of role.missing) ids.add(c);
  const order = courses.map((c) => c.id);
  const rank = (id: string) => (order.includes(id) ? order.indexOf(id) : order.length);
  return [...ids].sort((a, b) => rank(a) - rank(b) || a.localeCompare(b));
}

/**
 * Whether a record counted when the server answered but has run out since
 * by the client clock: the server's `usable` and `missing` for the
 * person's roles predate it, so no role of theirs may be shown as usable
 * until the server answers again.
 */
export function lapsedSinceFetch(record: TrainingView, now: number): boolean {
  return isCurrent(record.state) && !isCurrent(stateAt(record, now));
}

/** Whether any record of `person` has run out since the server answered. */
export function personLapsedSinceFetch(person: PersonView, now: number): boolean {
  return person.training.some((r) => lapsedSinceFetch(r, now));
}

/**
 * Whether a role may be shown as usable at `now`: the server said so and
 * none of the person's records has run out since (the site admin role is
 * always usable).
 */
export function roleUsableNow(person: PersonView, role: PersonView["roles"][number], now: number): boolean {
  if (role.role === "site-admin") return role.usable;
  return role.usable && !personLapsedSinceFetch(person, now);
}

/**
 * The next moment (ms) after `now` at which a loaded record that counts
 * runs out (00:00 UTC the day after its last day); null when none will.
 */
export function nextLapse(view: PeopleView | undefined, now: number): number | null {
  let next: number | null = null;
  for (const person of view?.people ?? []) {
    for (const r of person.training) {
      if (r.withdrawn != null || r.state === "withdrawn") continue;
      const end = dayStart(r.expires_on) + DAY_MS;
      if (!Number.isNaN(end) && end > now && (next === null || end < next)) next = end;
    }
  }
  return next;
}

/** The longest delay `setTimeout` honours. */
const MAX_TIMEOUT_MS = 2 ** 31 - 1;

/**
 * Re-reads the people view and the permits the moment a loaded record runs
 * out, so the server's answer on which roles are usable, and which permit
 * steps the caller is offered or refused, arrives when it changes (no
 * event says so, and a tick that changes nothing is not published).
 */
export function useRecheckAtLapse(site: string, view: PeopleView | undefined): void {
  const queryClient = useQueryClient();
  useEffect(() => {
    const at = nextLapse(view, Date.now());
    if (at === null) return;
    const delay = Math.min(Math.max(0, at - Date.now()), MAX_TIMEOUT_MS);
    const timer = setTimeout(() => {
      void queryClient.invalidateQueries({ queryKey: keys.people(site) });
      void queryClient.invalidateQueries({ queryKey: keys.permits(site) });
    }, delay);
    return () => clearTimeout(timer);
  }, [site, view, queryClient]);
}

/** The roles of `person` a course is missing for. */
export function rolesMissing(person: PersonView, course: string): string[] {
  return person.roles.filter((r) => !r.usable && r.missing.includes(course)).map((r) => r.role);
}

/**
 * The default last day of a record passed on `passed`: the pass day plus
 * the course's months (a day past the end of a shorter month clamps to its
 * last day), less a day, as the server works it out. Null when the course
 * has no set validity or the day cannot be read.
 */
export function defaultExpiry(passed: string, months: number | null | undefined): string | null {
  const m = DATE.exec(passed);
  if (m === null || months == null) return null;
  const year = Number(m[1]);
  const month = Number(m[2]) - 1 + months;
  const lastDay = new Date(Date.UTC(year, month + 1, 0)).getUTCDate();
  const day = Math.min(Number(m[3]), lastDay);
  return isoDay(Date.UTC(year, month, day) - DAY_MS);
}

/**
 * A training refusal in plain words, one line per course, from the
 * people view: "Your gas testing training expired on 3 March 2026". For
 * the signer (`TrainingNotCurrent`) it reads their own records; without the
 * people view (loading, or it failed) it names the courses alone. For the
 * holder (`HolderTrainingNotCurrent`) it names the courses.
 */
export function refusalLines(
  refusal: TrainingRefusal,
  people: PeopleView | undefined,
  me: string | null,
  now: number,
): string[] {
  const t = copy.outcome.training;
  const name = (id: string) => courseMid(courseName(people?.courses, id));
  if (refusal.error === "HolderTrainingNotCurrent") return refusal.courses.map((c) => t.holderNotCurrent(name(c)));
  const person = me === null ? undefined : people?.people.find((p) => p.actor === me);
  const lines = refusal.courses.map((c) => {
    if (person === undefined) return t.yourNotCurrent(name(c));
    const standing = courseStanding(person, c, now);
    switch (standing.state) {
      case "expired":
        return t.yourExpired(name(c), dateLong(standing.record.expires_on));
      case "withdrawn":
        return t.yourWithdrawn(name(c), withdrawnDay(standing.record));
      case "missing":
        return t.yourMissing(name(c));
      default:
        // Current by the view now (renewed since, or read before it ran out).
        return t.yourNotCurrent(name(c));
    }
  });
  if (refusal.role != null && refusal.role !== "") lines.push(t.forRole(refusal.role));
  return lines;
}

/**
 * Runs one signed training command through the signing dialog, keeps its
 * recorded outcome for display, and re-reads what it may have changed
 * (whatever the result: a timed-out send may still have been recorded).
 */
export function useTrainingSign(site: string) {
  const queryClient = useQueryClient();
  const { run, dialog } = useSignedAction(site);
  const [last, setLast] = useState<EventBody | null>(null);
  const sign = useCallback(
    async (action: string, send: SendSigned): Promise<SignedResult> => {
      setLast(null);
      const result = await run(action, send);
      if (result.event !== undefined) setLast(result.event);
      void queryClient.invalidateQueries({ queryKey: keys.people(site) });
      void queryClient.invalidateQueries({ queryKey: keys.permits(site) });
      return result;
    },
    [run, queryClient, site],
  );
  return { sign, dialog, last };
}
