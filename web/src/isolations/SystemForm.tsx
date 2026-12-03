// The isolation authority's two forms: define a system (id, name, kind,
// the spaces it serves and its isolation points) and plan an isolation (an
// id and the systems to lock out). Both are signed; the inputs are checked
// here only for completeness, the server checks everything else and its
// recorded outcome is shown.

import { useId, useState, type FormEvent, type ReactNode } from "react";

import { Button } from "@/components/ui/button";
import { Card } from "@/components/ui/card";
import { Checkbox } from "@/components/ui/checkbox";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { NativeSelect } from "@/components/ui/native-select";
import { cn } from "@/lib/utils";

import { api, apiPath } from "../api/client";
import type { Recorded } from "../api/events";
import type { SpaceView, SystemView } from "../api/queries";
import { Notice } from "../app/Notice";
import { SOFT_CARD } from "../app/soft";
import { copy } from "../copy";
import { groupByLevel } from "../map/SpaceList";
import { Outcome } from "../outcome/Outcome";
import { FORM_SECTION } from "../permits/VolumePicker";
import { SECTION_TITLE } from "../permits/section";
import { useIsolationSign } from "./model";

interface PointFields {
  key: number;
  id: string;
  name: string;
  space: string;
  method: string;
}

function Problems({ errors }: { errors: readonly string[] }) {
  if (errors.length === 0) return null;
  return (
    // Input problems: weight and a bar, not a safety colour.
    <Notice tone="problem" role="alert">
      <ul className="grid list-disc gap-1 pl-4">
        {errors.map((m) => (
          <li key={m}>{m}</li>
        ))}
      </ul>
    </Notice>
  );
}

function Field({
  id,
  label,
  hint,
  children,
}: {
  id: string;
  label: string;
  hint?: string;
  children: ReactNode;
}) {
  return (
    <div className="grid content-start gap-2">
      <Label htmlFor={id}>{label}</Label>
      {children}
      {hint !== undefined && (
        <p id={`${id}-hint`} className="text-xs text-muted-foreground">
          {hint}
        </p>
      )}
    </div>
  );
}

/** Defines (or replaces) a system: signed `define_system`. */
export function SystemForm({ site, spaces }: { site: string; spaces: readonly SpaceView[] }) {
  const uid = useId();
  const { sign, dialog, last } = useIsolationSign(site);
  const [id, setId] = useState("");
  const [name, setName] = useState("");
  const [kind, setKind] = useState("");
  const [serves, setServes] = useState<readonly string[]>([]);
  const [nextKey, setNextKey] = useState(1);
  const [points, setPoints] = useState<PointFields[]>([{ key: 0, id: "", name: "", space: "", method: "" }]);
  const [errors, setErrors] = useState<string[]>([]);
  const groups = groupByLevel(spaces);

  const setPoint = (key: number, patch: Partial<PointFields>) =>
    setPoints((ps) => ps.map((p) => (p.key === key ? { ...p, ...patch } : p)));
  const addPoint = () => {
    setPoints((ps) => [...ps, { key: nextKey, id: "", name: "", space: "", method: "" }]);
    setNextKey((k) => k + 1);
  };
  const toggleServes = (space: string, on: boolean) =>
    setServes((s) => (on ? [...s, space] : s.filter((x) => x !== space)));

  function check(): string[] {
    const out: string[] = [];
    if (id.trim() === "") out.push(copy.isolations.missingSystemId);
    if (name.trim() === "") out.push(copy.isolations.missingSystemName);
    if (serves.length === 0) out.push(copy.isolations.missingServes);
    if (points.some((p) => p.id.trim() === "" || p.name.trim() === "" || p.space === "" || p.method.trim() === "")) {
      out.push(copy.isolations.missingPoint);
    }
    return out;
  }

  async function submit(e: FormEvent<HTMLFormElement>) {
    e.preventDefault();
    const problems = check();
    setErrors(problems);
    if (problems.length > 0) return;
    const system = {
      id: id.trim(),
      name: name.trim(),
      kind: kind.trim(),
      // In model order, as the site lists them.
      serves: spaces.map((s) => s.id).filter((s) => serves.includes(s)),
      points: points.map((p) => ({ id: p.id.trim(), name: p.name.trim(), space: p.space, method: p.method.trim() })),
    };
    const result = await sign("define_system", (sig) =>
      api.post<Recorded>(apiPath`/api/sites/${site}/systems`, { system, ...sig }),
    );
    if (result.kind === "ok") {
      setId("");
      setName("");
      setKind("");
      setServes([]);
      setPoints([{ key: nextKey, id: "", name: "", space: "", method: "" }]);
      setNextKey((k) => k + 1);
    }
  }

  const titleId = `${uid}-title`;
  return (
    <Card className={cn(SOFT_CARD, "gap-0 p-5 md:p-6")}>
      <form className="grid gap-5" aria-labelledby={titleId} onSubmit={(e) => void submit(e)} noValidate>
        <div className="grid gap-1">
          <h2 id={titleId} className={SECTION_TITLE}>
            {copy.isolations.defineTitle}
          </h2>
          <p className="text-sm text-muted-foreground">{copy.isolations.defineIntro}</p>
        </div>
        <div className="grid gap-4 sm:grid-cols-2">
          <Field id={`${uid}-id`} label={copy.isolations.systemId} hint={copy.isolations.systemIdHint}>
            <Input
              id={`${uid}-id`}
              value={id}
              autoComplete="off"
              className="font-mono"
              aria-describedby={`${uid}-id-hint`}
              onChange={(e) => setId(e.target.value)}
            />
          </Field>
          <Field id={`${uid}-name`} label={copy.isolations.systemName}>
            <Input id={`${uid}-name`} value={name} autoComplete="off" onChange={(e) => setName(e.target.value)} />
          </Field>
          <Field id={`${uid}-kind`} label={copy.isolations.systemKind} hint={copy.isolations.systemKindHint}>
            <Input
              id={`${uid}-kind`}
              value={kind}
              autoComplete="off"
              aria-describedby={`${uid}-kind-hint`}
              onChange={(e) => setKind(e.target.value)}
            />
          </Field>
        </div>

        <fieldset className="grid gap-3">
          <legend className={FORM_SECTION}>{copy.isolations.servesLegend}</legend>
          {groups.map((g) => (
            <div key={g.level ?? "other"} className="grid gap-1.5">
              <p className="text-xs font-bold tracking-[0.08em] text-muted-foreground uppercase">{g.title}</p>
              <div className="grid gap-1.5 sm:grid-cols-2">
                {g.spaces.map((s) => (
                  <div key={s.id} className="flex min-h-9 items-center gap-2">
                    <Checkbox
                      id={`${uid}-serves-${s.id}`}
                      checked={serves.includes(s.id)}
                      onCheckedChange={(c) => toggleServes(s.id, c === true)}
                    />
                    <Label htmlFor={`${uid}-serves-${s.id}`} className="font-normal">
                      {s.name}
                    </Label>
                  </div>
                ))}
              </div>
            </div>
          ))}
        </fieldset>

        <fieldset className="grid gap-3">
          <legend className={FORM_SECTION}>{copy.isolations.pointsLegend}</legend>
          {points.map((p, i) => {
            const k = `${uid}-p${p.key}`;
            return (
              <div key={p.key} role="group" aria-labelledby={`${k}-title`} className="grid gap-3 rounded-2xl bg-tile p-4">
                <div className="flex items-center justify-between gap-2">
                  <p id={`${k}-title`} className="text-sm font-bold">
                    {copy.isolations.pointHeading(i + 1)}
                  </p>
                  {points.length > 1 && (
                    <Button
                      type="button"
                      variant="ghost"
                      size="sm"
                      onClick={() => setPoints((ps) => ps.filter((x) => x.key !== p.key))}
                    >
                      {copy.isolations.removePoint(i + 1)}
                    </Button>
                  )}
                </div>
                <div className="grid gap-3 sm:grid-cols-2">
                  <Field id={`${k}-id`} label={copy.isolations.pointId}>
                    <Input
                      id={`${k}-id`}
                      value={p.id}
                      autoComplete="off"
                      className="bg-background font-mono"
                      onChange={(e) => setPoint(p.key, { id: e.target.value })}
                    />
                  </Field>
                  <Field id={`${k}-name`} label={copy.isolations.pointName}>
                    <Input
                      id={`${k}-name`}
                      value={p.name}
                      autoComplete="off"
                      className="bg-background"
                      onChange={(e) => setPoint(p.key, { name: e.target.value })}
                    />
                  </Field>
                  <Field id={`${k}-space`} label={copy.isolations.pointSpace}>
                    <NativeSelect
                      id={`${k}-space`}
                      value={p.space}
                      className="bg-background"
                      onChange={(e) => setPoint(p.key, { space: e.target.value })}
                    >
                      <option value="">{copy.isolations.chooseSpace}</option>
                      {groups.flatMap((g) =>
                        g.spaces.map((s) => (
                          <option key={s.id} value={s.id}>
                            {s.name}
                          </option>
                        )),
                      )}
                    </NativeSelect>
                  </Field>
                  <Field id={`${k}-method`} label={copy.isolations.pointMethod} hint={copy.isolations.pointMethodHint}>
                    <Input
                      id={`${k}-method`}
                      value={p.method}
                      autoComplete="off"
                      className="bg-background"
                      aria-describedby={`${k}-method-hint`}
                      onChange={(e) => setPoint(p.key, { method: e.target.value })}
                    />
                  </Field>
                </div>
              </div>
            );
          })}
          <Button type="button" variant="outline" className="w-fit" onClick={addPoint}>
            {copy.isolations.addPoint}
          </Button>
        </fieldset>

        <Problems errors={errors} />
        <div>
          <Button type="submit" size="lg" className="font-bold">
            {copy.isolations.defineSubmit}
          </Button>
        </div>
        {last !== null && (
          <div aria-live="polite">
            <h3 className="sr-only">{copy.isolations.lastOutcome}</h3>
            <Outcome event={last} />
          </div>
        )}
      </form>
      {dialog}
    </Card>
  );
}

/** Plans an isolation over chosen systems: signed `plan_isolation`. */
export function PlanForm({ site, systems }: { site: string; systems: readonly SystemView[] }) {
  const uid = useId();
  const { sign, dialog, last } = useIsolationSign(site);
  const [certificate, setCertificate] = useState("");
  const [chosen, setChosen] = useState<readonly string[]>([]);
  const [errors, setErrors] = useState<string[]>([]);
  const available = systems.filter((s) => !s.retired);

  async function submit(e: FormEvent<HTMLFormElement>) {
    e.preventDefault();
    const problems: string[] = [];
    if (certificate.trim() === "") problems.push(copy.isolations.missingCertificateId);
    const picked = available.map((s) => s.id).filter((s) => chosen.includes(s));
    if (picked.length === 0) problems.push(copy.isolations.missingPlanSystems);
    setErrors(problems);
    if (problems.length > 0) return;
    const result = await sign("plan_isolation", (sig) =>
      api.post<Recorded>(apiPath`/api/sites/${site}/certificates`, {
        certificate: certificate.trim(),
        systems: picked,
        ...sig,
      }),
    );
    if (result.kind === "ok") {
      setCertificate("");
      setChosen([]);
    }
  }

  const titleId = `${uid}-title`;
  return (
    <Card className={cn(SOFT_CARD, "gap-0 p-5 md:p-6")}>
      <form className="grid gap-5" aria-labelledby={titleId} onSubmit={(e) => void submit(e)} noValidate>
        <div className="grid gap-1">
          <h2 id={titleId} className={SECTION_TITLE}>
            {copy.isolations.planTitle}
          </h2>
          <p className="text-sm text-muted-foreground">{copy.isolations.planIntro}</p>
        </div>
        <Field id={`${uid}-id`} label={copy.isolations.certificateId} hint={copy.isolations.certificateIdHint}>
          <Input
            id={`${uid}-id`}
            value={certificate}
            autoComplete="off"
            className="font-mono"
            aria-describedby={`${uid}-id-hint`}
            onChange={(e) => setCertificate(e.target.value)}
          />
        </Field>
        <fieldset className="grid gap-1.5">
          <legend className={FORM_SECTION}>{copy.isolations.planSystems}</legend>
          {available.length === 0 && <p className="text-sm text-muted-foreground">{copy.isolations.noSystems}</p>}
          {available.map((s) => (
            <div key={s.id} className="flex min-h-9 items-center gap-2">
              <Checkbox
                id={`${uid}-sys-${s.id}`}
                checked={chosen.includes(s.id)}
                onCheckedChange={(c) =>
                  setChosen((x) => (c === true ? [...x, s.id] : x.filter((y) => y !== s.id)))
                }
              />
              <Label htmlFor={`${uid}-sys-${s.id}`} className="font-normal">
                {s.name}
              </Label>
            </div>
          ))}
        </fieldset>
        <Problems errors={errors} />
        <div>
          <Button type="submit" size="lg" className="font-bold">
            {copy.isolations.planSubmit}
          </Button>
        </div>
        {last !== null && (
          <div aria-live="polite">
            <h3 className="sr-only">{copy.isolations.lastOutcome}</h3>
            <Outcome event={last} />
          </div>
        )}
      </form>
      {dialog}
    </Card>
  );
}
