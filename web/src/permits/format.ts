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
