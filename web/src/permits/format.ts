// Time formatting shared by the permit screens.

/** A server timestamp in the viewer's local time (as sent if unparseable). */
export function when(t: string): string {
  const d = new Date(t);
  return Number.isNaN(d.getTime()) ? t : d.toLocaleString();
}

/** `<input type="datetime-local">` value (local time, minutes) for an instant. */
export function toLocalInput(t: number): string {
  const d = new Date(t);
  const p = (n: number) => String(n).padStart(2, "0");
  return `${d.getFullYear()}-${p(d.getMonth() + 1)}-${p(d.getDate())}T${p(d.getHours())}:${p(d.getMinutes())}`;
}

/** The instant of a `datetime-local` value (NaN when empty or invalid). */
export function fromLocalInput(value: string): number {
  return value === "" ? NaN : new Date(value).getTime();
}

/** "Today 02:42", or "21 Nov 18:05" on another day: local time, 24-hour clock. */
export function whenShort(t: string, now: Date = new Date()): string {
  const d = new Date(t);
  if (Number.isNaN(d.getTime())) return t;
  const p = (n: number) => String(n).padStart(2, "0");
  const hm = `${p(d.getHours())}:${p(d.getMinutes())}`;
  const sameDay =
    d.getFullYear() === now.getFullYear() &&
    d.getMonth() === now.getMonth() &&
    d.getDate() === now.getDate();
  if (sameDay) return `Today ${hm}`;
  const month = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"][d.getMonth()];
  return `${d.getDate()} ${month} ${hm}`;
}
