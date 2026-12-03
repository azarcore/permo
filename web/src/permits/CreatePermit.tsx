// Creates a permit (unsigned): permit type from the catalog, an id
// suggested from the type (`HOT-2` after `HOT-1`), holder (defaults to the
// caller), volume (a space's shape or a numeric box) and a window no longer
// than the type's `max_duration_hours`, and the systems the work needs
// isolated or live (those serving the chosen space first; a type the packs
// mark `isolation = "required"` needs one isolated). The server records the outcome,
// which is shown as it was recorded (a refusal in plain words).

import { useQueryClient } from "@tanstack/react-query";
import { useId, useState, type FormEvent } from "react";
import { Link } from "react-router";

import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { NativeSelect } from "@/components/ui/native-select";

import { useAuth } from "../api/auth";
import { api, apiPath, userMessage } from "../api/client";
import type { EventBody, Recorded, Shape } from "../api/events";
import { keys } from "../api/keys";
import {
  toRfc3339,
  useCatalog,
  useIsolations,
  useMembers,
  useModel,
  usePermits,
  type PermitView,
  type SpaceView,
  type SystemNeed,
  type SystemView,
} from "../api/queries";
import { ErrorNotice } from "../app/Notice";
import { paths } from "../app/paths";
import { copy, localName } from "../copy";
import { roomsOverlapping } from "../map/plan";
import { Outcome, isRefusal } from "../outcome/Outcome";
import { actorLabel } from "../people/ActorName";
import { fromLocalInput, toLocalInput } from "./format";
import { FORM_SECTION, VolumePicker } from "./VolumePicker";

const MINUTE = 60_000;
const HOUR = 60 * MINUTE;

/** "core/hot-work" → "HOT". */
export function idPrefix(permitType: string): string {
  const local = permitType.split("/").pop() ?? permitType;
  const word = local.split(/[-_\s]+/).find((w) => w !== "") ?? "P";
  return word.toUpperCase();
}

/** `<PREFIX>-<n>`, one past the highest `<PREFIX>-<number>` already used. */
export function suggestId(permitType: string, permits: readonly PermitView[]): string {
  const prefix = idPrefix(permitType);
  let highest = 0;
  for (const p of permits) {
    if (!p.id.startsWith(`${prefix}-`)) continue;
    const rest = p.id.slice(prefix.length + 1);
    if (/^\d+$/.test(rest)) highest = Math.max(highest, Number(rest));
  }
  return `${prefix}-${highest + 1}`;
}

/** The spaces a volume touches: the rooms it overlaps and every space they lie in. */
function spacesTouched(volume: Shape | null, spaces: readonly SpaceView[]): Set<string> {
  const out = new Set<string>();
  if (volume === null) return out;
  const byId = new Map(spaces.map((s) => [s.id, s]));
  for (const room of roomsOverlapping(volume, spaces)) {
    let at: SpaceView | undefined = room;
    while (at !== undefined && !out.has(at.id)) {
      out.add(at.id);
      at = at.parent === null || at.parent === undefined ? undefined : byId.get(at.parent);
    }
  }
  return out;
}

/**
 * Systems a permit may name (not retired), those serving a space the volume
 * touches first; otherwise in the server's order.
 */
export function suggestedSystems(
  systems: readonly SystemView[],
  volume: Shape | null,
  spaces: readonly SpaceView[],
): { system: SystemView; serves: boolean }[] {
  const touched = spacesTouched(volume, spaces);
  const rows = systems
    .filter((s) => !s.retired)
    .map((system) => ({ system, serves: system.serves.some((id) => touched.has(id)) }));
  return [...rows.filter((r) => r.serves), ...rows.filter((r) => !r.serves)];
}

type NeedChoice = "" | SystemNeed["need"];

export function CreatePermit({ site }: { site: string }) {
  const id = useId();
  const queryClient = useQueryClient();
  const { actor } = useAuth();
  const catalog = useCatalog(site);
  const members = useMembers(site);
  const permits = usePermits(site);
  const isolations = useIsolations(site);
  const model = useModel(site);

  const types = catalog.data?.permit_types ?? [];
  const [typeId, setTypeId] = useState<string | null>(null);
  const permitType = types.find((t) => t.id === typeId) ?? types[0];
  const maxHours = permitType?.max_duration_hours;

  const [permitId, setPermitId] = useState<string | null>(null);
  const [holder, setHolder] = useState<string | null>(null);
  const [volume, setVolume] = useState<Shape | null>(null);
  const [needs, setNeeds] = useState<Readonly<Record<string, NeedChoice>>>({});
  const [start, setStart] = useState(() => toLocalInput(Math.ceil(Date.now() / MINUTE) * MINUTE));
  const [end, setEnd] = useState<string | null>(null);
  const [errors, setErrors] = useState<string[]>([]);
  const [busy, setBusy] = useState(false);
  const [failure, setFailure] = useState<string | null>(null);
  const [result, setResult] = useState<{ permit: string; event: EventBody } | null>(null);

  const startAt = fromLocalInput(start);
  const latestEnd =
    maxHours === undefined || Number.isNaN(startAt) ? undefined : toLocalInput(startAt + maxHours * HOUR);
  // Until the user picks an end, it follows the start at the type's maximum.
  const endShown = end ?? latestEnd ?? "";
  const suggested = permitType === undefined ? "" : suggestId(permitType.id, permits.data ?? []);
  const idShown = permitId ?? suggested;
  const holderShown = holder ?? actor ?? "";
  const systemRows = suggestedSystems(isolations.data?.systems ?? [], volume, model.data?.spaces ?? []);
  // Only systems still offered count (a system retired meanwhile drops out).
  const chosenSystems: SystemNeed[] = systemRows.flatMap(({ system }) => {
    const need = needs[system.id] ?? "";
    return need === "" ? [] : [{ system: system.id, need }];
  });

  function check(): string[] {
    const out: string[] = [];
    if (idShown.trim() === "") out.push(copy.create.missingId);
    if (holderShown === "") out.push(copy.create.missingHolder);
    if (volume === null) out.push(copy.create.missingVolume);
    const endAt = fromLocalInput(endShown);
    if (Number.isNaN(startAt) || Number.isNaN(endAt)) out.push(copy.create.missingTime);
    else if (endAt <= startAt) out.push(copy.create.endBeforeStart);
    else if (maxHours !== undefined && endAt - startAt > maxHours * HOUR) out.push(copy.create.tooLong(maxHours));
    // The pack's rule (the server refuses the request without it).
    if (permitType?.isolation === "required" && !chosenSystems.some((s) => s.need === "isolated")) {
      out.push(copy.create.isolationRequired);
    }
    return out;
  }

  async function submit(e?: FormEvent<HTMLFormElement>) {
    e?.preventDefault();
    if (busy || permitType === undefined) return;
    const problems = check();
    setErrors(problems);
    setFailure(null);
    if (problems.length > 0 || volume === null) return;
    const permit = idShown.trim();
    setBusy(true);
    setResult(null);
    try {
      const recorded = await api.post<Recorded>(apiPath`/api/sites/${site}/permits`, {
        permit,
        permit_type: permitType.id,
        holder: holderShown,
        volume,
        window: { start: toRfc3339(startAt), end: toRfc3339(fromLocalInput(endShown)) },
        ...(chosenSystems.length > 0 ? { systems: chosenSystems } : {}),
      });
      setResult({ permit, event: recorded.event });
      // A new permit: the next suggestion counts it.
      if (!isRefusal(recorded.event)) setPermitId(null);
    } catch (err) {
      setFailure(userMessage(err));
    } finally {
      setBusy(false);
      void queryClient.invalidateQueries({ queryKey: keys.permits(site) });
    }
  }

  const titleId = `${id}-title`;
  if (catalog.isSuccess && types.length === 0) {
    return <p className="text-sm">{copy.create.noPermitTypes}</p>;
  }

  return (
    <form className="grid max-w-2xl gap-5" aria-labelledby={titleId} onSubmit={(e) => void submit(e)} noValidate>
      <div className="grid gap-1">
        <h2 id={titleId} className="text-xl leading-tight font-extrabold tracking-[-0.02em]">
          {copy.create.title}
        </h2>
        <p className="text-sm text-muted-foreground">{copy.create.intro}</p>
      </div>

      <h3 className={FORM_SECTION}>{copy.create.sectionWork}</h3>
      <div className="grid gap-4 sm:grid-cols-2">
        <div className="grid gap-2 sm:col-span-2">
          <Label htmlFor={`${id}-type`}>{copy.create.permitType}</Label>
          <NativeSelect id={`${id}-type`} value={permitType?.id ?? ""} onChange={(e) => setTypeId(e.target.value)}>
            {types.map((t) => (
              <option key={t.id} value={t.id}>
                {localName(t.id)} ({t.id})
              </option>
            ))}
          </NativeSelect>
        </div>

        <div className="grid content-start gap-2">
          <Label htmlFor={`${id}-id`}>{copy.create.permitId}</Label>
          <Input
            id={`${id}-id`}
            className="font-mono"
            value={idShown}
            autoComplete="off"
            aria-describedby={`${id}-id-hint`}
            onChange={(e) => setPermitId(e.target.value)}
          />
          <p id={`${id}-id-hint`} className="text-xs text-muted-foreground">
            {copy.create.permitIdHint}
          </p>
        </div>

        <div className="grid content-start gap-2">
          <Label htmlFor={`${id}-holder`}>{copy.create.holder}</Label>
          <NativeSelect id={`${id}-holder`} value={holderShown} onChange={(e) => setHolder(e.target.value)}>
            {holderShown === "" && <option value="">{copy.permits.chooseMember}</option>}
            {(members.data ?? []).map((m) => (
              <option key={m.actor} value={m.actor}>
                {actorLabel(members.data, m.actor)}
                {m.actor === actor ? ` ${copy.create.self}` : ""}
              </option>
            ))}
            {actor !== null && members.data !== undefined && !members.data.some((m) => m.actor === actor) && (
              <option value={actor}>{copy.create.you}</option>
            )}
          </NativeSelect>
        </div>
      </div>

      <VolumePicker site={site} onChange={setVolume} />

      <fieldset className="grid gap-3" aria-describedby={`${id}-systems-intro`}>
        <legend className={FORM_SECTION}>{copy.create.sectionSystems}</legend>
        <p id={`${id}-systems-intro`} className="-mt-1 text-xs text-muted-foreground">
          {copy.create.systemsIntro}
        </p>
        {isolations.isPending && <p className="text-sm text-muted-foreground">{copy.create.systemsLoading}</p>}
        {isolations.isError && (
          <ErrorNotice message={userMessage(isolations.error)} onRetry={() => void isolations.refetch()} />
        )}
        {isolations.isSuccess && systemRows.length === 0 && (
          <p className="text-sm text-muted-foreground">{copy.create.noSystems}</p>
        )}
        {systemRows.length > 0 && (
          <div className="grid gap-3 sm:grid-cols-2">
            {systemRows.map(({ system, serves }) => {
              const fieldId = `${id}-system-${system.id}`;
              return (
                <div key={system.id} className="grid content-start gap-1.5">
                  <Label htmlFor={fieldId}>{system.name}</Label>
                  {serves && (
                    <p id={`${fieldId}-serves`} className="text-xs font-semibold">
                      {copy.create.servesHere}
                    </p>
                  )}
                  <NativeSelect
                    id={fieldId}
                    value={needs[system.id] ?? ""}
                    aria-describedby={serves ? `${fieldId}-serves` : undefined}
                    onChange={(e) => setNeeds((n) => ({ ...n, [system.id]: e.target.value as NeedChoice }))}
                  >
                    <option value="">{copy.create.needNone}</option>
                    <option value="isolated">{copy.create.needIsolated}</option>
                    <option value="live">{copy.create.needLive}</option>
                  </NativeSelect>
                </div>
              );
            })}
          </div>
        )}
      </fieldset>

      <h3 className={FORM_SECTION}>{copy.create.sectionWhen}</h3>
      <div className="grid gap-4 sm:grid-cols-2">
        <div className="grid content-start gap-2">
          <Label htmlFor={`${id}-start`}>{copy.create.start}</Label>
          <Input id={`${id}-start`} type="datetime-local" value={start} onChange={(e) => setStart(e.target.value)} />
        </div>
        <div className="grid content-start gap-2">
          <Label htmlFor={`${id}-end`}>{copy.create.end}</Label>
          <Input
            id={`${id}-end`}
            type="datetime-local"
            value={endShown}
            min={start}
            max={latestEnd}
            aria-describedby={`${id}-end-hint`}
            onChange={(e) => setEnd(e.target.value)}
          />
          {maxHours !== undefined && (
            <p id={`${id}-end-hint`} className="text-xs text-muted-foreground">
              {copy.create.maxDuration(maxHours)}
            </p>
          )}
        </div>
      </div>

      {errors.length > 0 && (
        // Input problems: weight and a bar, not a safety colour.
        <div className="flex gap-3 rounded-xl border-l-4 border-foreground bg-tile px-4 py-3 text-sm" role="alert">
          <span
            className="grid size-5 shrink-0 place-items-center rounded-full bg-foreground text-xs font-bold text-background"
            aria-hidden="true"
          >
            !
          </span>
          <ul className="grid list-disc gap-1 pl-4 font-medium">
            {errors.map((m) => (
              <li key={m}>{m}</li>
            ))}
          </ul>
        </div>
      )}

      <div>
        <Button type="submit" size="lg" className="font-bold" disabled={busy}>
          {busy ? copy.create.submitting : copy.create.submit}
        </Button>
      </div>

      {failure !== null && <ErrorNotice message={failure} onRetry={() => void submit()} />}

      {result !== null && (
        <div className="grid gap-2" aria-live="polite">
          <Outcome event={result.event} />
          {!isRefusal(result.event) && (
            <p>
              <Link
                to={paths.permit(site, result.permit)}
                // 44 px tall on a phone.
                className="inline-flex min-h-11 items-center rounded-xl text-sm font-bold text-primary underline-offset-4 hover:underline md:min-h-0"
              >
                {copy.create.openPermit(result.permit)}
              </Link>
            </p>
          )}
        </div>
      )}
    </form>
  );
}
