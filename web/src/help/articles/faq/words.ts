// Role names for FAQ text, from the help context (the site's own labels).

import type { HelpContext } from "../../context";

/** A role's name mid-sentence: "area authority". */
export function role(ctx: HelpContext, id: string): string {
  return ctx.roleName(id);
}

/** A role's name at the start of a sentence: "Area authority". */
export function Role(ctx: HelpContext, id: string): string {
  const name = ctx.roleName(id);
  return name.charAt(0).toUpperCase() + name.slice(1);
}

/** "a" or "an" before a role's name. */
export function aRole(ctx: HelpContext, id: string): string {
  const name = ctx.roleName(id);
  return `${/^[aeiou]/i.test(name) ? "an" : "a"} ${name}`;
}

/** "A" or "An" before a role's name, at the start of a sentence. */
export function ARole(ctx: HelpContext, id: string): string {
  const s = aRole(ctx, id);
  return s.charAt(0).toUpperCase() + s.slice(1);
}
