// The names help fills into its text, taken from queries the app already
// makes (no new requests). While they load, or if they failed, every name
// falls back to a plain generic word, never blank and never an id.

import { useMemo } from "react";

import { useCatalog, usePeople } from "../api/queries";
import { useSite } from "../api/sites";
import { localName, roleLabel } from "../copy";

export interface HelpContext {
  roleName(id: string): string;
  courseName(id: string): string;
  workTypeName(id: string): string;
  controlName(id: string): string;
  /** The roles the signed-in person holds at this site (lapsed training included). */
  heldRoles: ReadonlySet<string>;
}

const NO_ROLES: ReadonlySet<string> = new Set();

/** Generic words only: for tests and while the site's data is loading. */
export function staticHelpContext(): HelpContext {
  return {
    roleName: roleLabel,
    courseName: () => "the required course",
    workTypeName: () => "this work type",
    controlName: () => "this control",
    heldRoles: NO_ROLES,
  };
}

export function useHelpContext(site: string): HelpContext {
  const catalog = useCatalog(site).data;
  const people = usePeople(site).data;
  const roles = useSite(site).data?.roles_of_caller;
  return useMemo(() => {
    const courses = new Map((people?.courses ?? []).map((c) => [c.id, c.name]));
    const workTypes = new Map((catalog?.work_types ?? []).map((w) => [w.id, w.name]));
    const controls = new Set((catalog?.controls ?? []).map((c) => c.kind));
    const named = (s: string | undefined, fallback: string) => (s && s.trim() !== "" ? s : fallback);
    return {
      roleName: roleLabel,
      courseName: (id) => named(courses.get(id), "the required course"),
      workTypeName: (id) => named(workTypes.get(id), "this work type"),
      controlName: (id) => (controls.has(id) ? localName(id) : "this control"),
      heldRoles: roles ? new Set(roles) : NO_ROLES,
    };
  }, [catalog, people, roles]);
}
