// Reading the isolations view for display: system names (the reason phrases
// and every screen show names, never ids where a name is known), the spaces
// locked out by held systems (the map's marking, "check here"), and the
// signed isolation actions' shared plumbing. Display only: what is held, and
// what is allowed, is the server's.

import { useQueryClient } from "@tanstack/react-query";
import { useCallback, useMemo, useState } from "react";

import type { EventBody } from "../api/events";
import { copy } from "../copy";
import { keys } from "../api/keys";
import {
  useIsolations,
  type CertificateView,
  type IsolationsView,
  type SpaceView,
  type SystemView,
} from "../api/queries";
import { useSignedAction, type SendSigned, type SignedResult } from "../sign/useSignedAction";

/** System id → name. */
export function systemNames(view: IsolationsView | undefined): ReadonlyMap<string, string> {
  return new Map((view?.systems ?? []).map((s) => [s.id, s.name]));
}

/** The site's system names (empty until loaded, or when it fails: ids are shown then). */
export function useSystemNames(site: string, { enabled = true }: { enabled?: boolean } = {}): ReadonlyMap<string, string> {
  const { data } = useIsolations(site, { enabled });
  return useMemo(() => systemNames(data), [data]);
}

/** A system's name, else its id. */
export function systemName(names: ReadonlyMap<string, string>, id: string): string {
  return names.get(id) ?? id;
}

/** The ids of `space` and every space above it. */
function selfAndAncestors(space: string, byId: ReadonlyMap<string, SpaceView>): string[] {
  const out: string[] = [];
  const seen = new Set<string>();
  let at: string | null | undefined = space;
  while (at !== null && at !== undefined && !seen.has(at)) {
    seen.add(at);
    out.push(at);
    at = byId.get(at)?.parent;
  }
  return out;
}

/**
 * The certificates holding a system, in words: each id, and "(reported
 * lost)" after one reported lost (a lost isolation still holds, but must
 * not read as an intact lockout).
 */
export function holdersText(
  ids: readonly string[],
  certificates: ReadonlyMap<string, CertificateView> | undefined,
): string {
  return ids.map((id) => (certificates?.get(id)?.state === "lost" ? copy.isolations.holderLost(id) : id)).join(", ");
}

/** Certificates by id. */
export function certificatesById(view: IsolationsView | undefined): ReadonlyMap<string, CertificateView> {
  return new Map((view?.certificates ?? []).map((c) => [c.id, c]));
}

/** Systems held now (some certificate holds them). */
export function heldSystems(view: IsolationsView | undefined): SystemView[] {
  return (view?.systems ?? []).filter((s) => s.held_by.length > 0);
}

/**
 * The spaces a held system serves, and every space inside one (a system
 * serving a level locks out its rooms too): the map marks these.
 */
export function lockedOutSpaces(
  view: IsolationsView | undefined,
  spaces: readonly SpaceView[],
): ReadonlySet<string> {
  const served = new Set(heldSystems(view).flatMap((s) => s.serves));
  if (served.size === 0) return served;
  const byId = new Map(spaces.map((s) => [s.id, s]));
  const out = new Set<string>();
  for (const s of spaces) {
    if (selfAndAncestors(s.id, byId).some((id) => served.has(id))) out.add(s.id);
  }
  for (const id of served) out.add(id);
  return out;
}

/** Held systems serving `space` or a space it lies in. */
export function systemsLockedOutIn(
  view: IsolationsView | undefined,
  space: string,
  spaces: readonly SpaceView[],
): SystemView[] {
  const byId = new Map(spaces.map((s) => [s.id, s]));
  const here = new Set(selfAndAncestors(space, byId));
  return heldSystems(view).filter((s) => s.serves.some((id) => here.has(id)));
}

/**
 * Runs one signed isolation command through the signing dialog, keeps its
 * recorded outcome for display, and re-reads what it may have changed
 * (whatever the result: a timed-out send may still have been recorded).
 */
export function useIsolationSign(site: string) {
  const queryClient = useQueryClient();
  const { run, dialog } = useSignedAction(site);
  const [last, setLast] = useState<EventBody | null>(null);
  const sign = useCallback(
    async (action: string, send: SendSigned): Promise<SignedResult> => {
      setLast(null);
      const result = await run(action, send);
      if (result.event !== undefined) setLast(result.event);
      void queryClient.invalidateQueries({ queryKey: keys.isolations(site) });
      void queryClient.invalidateQueries({ queryKey: keys.permits(site) });
      return result;
    },
    [run, queryClient, site],
  );
  return { sign, dialog, last };
}
