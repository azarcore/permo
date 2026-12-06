// "Record training": a competency assessor (or site admin) records a course
// someone else passed: the person, the course, the day passed, the last day
// it counts (by default the course's validity, kept in step with the day
// passed and the course until changed by hand) and the certificate
// reference, then signs. Nobody is offered themselves: the server refuses
// self-recording. The dates are checked before signing (a hint: the server
// judges every record) and the recorded outcome is shown.
//
// The parent keeps this mounted in one place: the record refreshes the
// people view, and that refetch must not unmount the open signing dialog
// or its outcome.

import { useId, useState, type FormEvent } from "react";

import { Button } from "@/components/ui/button";
import { Card } from "@/components/ui/card";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { NativeSelect } from "@/components/ui/native-select";
import { cn } from "@/lib/utils";

import { api, apiPath } from "../api/client";
import type { Recorded } from "../api/events";
import type { PeopleView } from "../api/queries";
import { SOFT_CARD } from "../app/soft";
import { useNow } from "../app/useNow";
import { copy } from "../copy";
import { Outcome } from "../outcome/Outcome";
import { SECTION_TITLE } from "../permits/section";
import { dateLong, defaultExpiry, todayUtc, useTrainingSign } from "./model";

type Problem = { field: string; text: string };

/** At most this many characters (the server's limit). */
const CERTIFICATE_MAX = 200;

export function TrainingForm({
  site,
  view,
  me,
  personName,
}: {
  site: string;
  view: PeopleView;
  /** The signed-in actor: never offered (nobody records their own training). */
  me: string | null;
  personName: (actor: string) => string;
}) {
  const id = useId();
  const p = copy.people;
  const now = useNow();
  const today = todayUtc(now);
  const { sign, dialog, last } = useTrainingSign(site);
  const [actor, setActor] = useState("");
  const [course, setCourse] = useState("");
  const [passed, setPassed] = useState(today);
  /** The last day typed by hand; null: the course's default. */
  const [expiresTyped, setExpiresTyped] = useState<string | null>(null);
  const [certificate, setCertificate] = useState("");
  const [problems, setProblems] = useState<Problem[]>([]);

  const others = view.people.filter((x) => x.actor !== me);
  const courseDef = view.courses.find((c) => c.id === course);
  const fallback = defaultExpiry(passed, courseDef?.valid_for_months);
  const expires = expiresTyped ?? fallback ?? "";

  const field = (name: string) => `${id}-${name}`;
  const problemId = (name: string) => `${id}-${name}-problem`;
  const problemOf = (name: string) => problems.find((x) => x.field === name);
  const invalid = (name: string) => problemOf(name) !== undefined || undefined;
  const describedBy = (name: string, ...more: string[]) =>
    [...more, problemOf(name) !== undefined ? problemId(name) : null].filter(Boolean).join(" ") || undefined;

  function submit(e: FormEvent<HTMLFormElement>) {
    e.preventDefault();
    const found: Problem[] = [];
    if (actor === "") found.push({ field: "actor", text: p.missingPersonPicked });
    if (course === "") found.push({ field: "course", text: p.missingCoursePicked });
    if (passed === "") found.push({ field: "passed", text: p.missingPassed });
    else if (passed > today) found.push({ field: "passed", text: p.passedInFuture });
    if (expires === "") found.push({ field: "expires", text: p.missingExpires });
    else if (passed !== "" && expires <= passed) found.push({ field: "expires", text: p.expiresBeforePassed });
    else if (fallback !== null && expires > fallback) found.push({ field: "expires", text: p.expiresTooLate(dateLong(fallback)) });
    const cert = certificate.trim();
    if (cert === "") found.push({ field: "certificate", text: p.missingCertificate });
    else if ([...cert].length > CERTIFICATE_MAX) found.push({ field: "certificate", text: p.certificateTooLong });
    setProblems(found);
    if (found.length > 0) {
      document.getElementById(field(found[0]?.field ?? ""))?.focus();
      return;
    }
    // The course's own validity is the server's default: sent only when changed.
    const body = {
      actor,
      course,
      passed_on: passed,
      ...(expires !== fallback ? { expires_on: expires } : {}),
      certificate: cert,
    };
    // What was typed stays until the record is made: a cancelled or failed
    // signing keeps it for another try.
    void sign("record_training", (sig) =>
      api.post<Recorded>(apiPath`/api/sites/${site}/training`, { ...body, ...sig }),
    ).then((result) => {
      if (result.kind === "ok") {
        setActor("");
        setCourse("");
        setPassed(todayUtc(Date.now()));
        setExpiresTyped(null);
        setCertificate("");
      }
    });
  }

  const headingId = `${id}-title`;
  const expiresHintId = `${id}-expires-hint`;
  const certificateHintId = `${id}-certificate-hint`;
  return (
    <Card className={cn(SOFT_CARD, "gap-4 p-5")}>
      <div className="grid gap-1">
        <h2 id={headingId} className={SECTION_TITLE}>
          {p.record}
        </h2>
        <p className="text-sm text-muted-foreground">{p.recordIntro}</p>
      </div>
      {view.courses.length === 0 ? (
        <p className="rounded-2xl bg-tile p-4 text-sm font-semibold">{p.noCourses}</p>
      ) : others.length === 0 ? (
        <p className="rounded-2xl bg-tile p-4 text-sm font-semibold">{p.noOneElse}</p>
      ) : (
        <form aria-labelledby={headingId} className="grid gap-4" onSubmit={submit} noValidate>
          <div className="grid gap-2">
            <Label htmlFor={field("actor")}>{p.person}</Label>
            <NativeSelect
              id={field("actor")}
              value={actor}
              className="bg-background"
              aria-invalid={invalid("actor")}
              aria-describedby={describedBy("actor")}
              onChange={(e) => setActor(e.target.value)}
            >
              <option value="">{p.choosePerson}</option>
              {others.map((x) => (
                <option key={x.actor} value={x.actor}>
                  {personName(x.actor)}
                </option>
              ))}
            </NativeSelect>
          </div>
          <div className="grid gap-2">
            <Label htmlFor={field("course")}>{p.course}</Label>
            <NativeSelect
              id={field("course")}
              value={course}
              className="bg-background"
              aria-invalid={invalid("course")}
              aria-describedby={describedBy("course")}
              onChange={(e) => {
                setCourse(e.target.value);
                setExpiresTyped(null);
              }}
            >
              <option value="">{p.chooseCourse}</option>
              {view.courses.map((c) => (
                <option key={c.id} value={c.id}>
                  {c.name}
                </option>
              ))}
            </NativeSelect>
          </div>
          <div className="grid gap-4 sm:grid-cols-2">
            <div className="grid content-start gap-2">
              <Label htmlFor={field("passed")}>{p.passed}</Label>
              <Input
                id={field("passed")}
                type="date"
                value={passed}
                max={today}
                className="bg-background"
                aria-invalid={invalid("passed")}
                aria-describedby={describedBy("passed")}
                onChange={(e) => {
                  setPassed(e.target.value);
                  setExpiresTyped(null);
                }}
              />
            </div>
            <div className="grid content-start gap-2">
              <Label htmlFor={field("expires")}>{p.expires}</Label>
              <Input
                id={field("expires")}
                type="date"
                value={expires}
                max={fallback ?? undefined}
                className="bg-background"
                aria-invalid={invalid("expires")}
                aria-describedby={describedBy("expires", course === "" ? "" : expiresHintId)}
                onChange={(e) => setExpiresTyped(e.target.value)}
              />
              {course !== "" && (
                <p id={expiresHintId} className="text-xs text-muted-foreground">
                  {fallback === null ? p.expiresHintNone : p.expiresHint(dateLong(fallback))}
                </p>
              )}
            </div>
          </div>
          <div className="grid gap-2">
            <Label htmlFor={field("certificate")}>{p.certificateLabel}</Label>
            <Input
              id={field("certificate")}
              value={certificate}
              autoComplete="off"
              className="bg-background"
              aria-invalid={invalid("certificate")}
              aria-describedby={describedBy("certificate", certificateHintId)}
              onChange={(e) => setCertificate(e.target.value)}
            />
            <p id={certificateHintId} className="text-xs text-muted-foreground">
              {p.certificateHint}
            </p>
          </div>
          {problems.length > 0 && (
            // An input problem: weight and a bar, not a safety colour.
            <div role="alert" className="border-l-4 border-foreground pl-2 text-sm font-semibold">
              <ul className="grid gap-1">
                {problems.map((x) => (
                  <li key={x.field + x.text} id={problemId(x.field)}>
                    {x.text}
                  </li>
                ))}
              </ul>
            </div>
          )}
          <Button type="submit" className="w-fit font-bold">
            {p.continueToSign}
          </Button>
        </form>
      )}
      {last !== null && (
        <div aria-live="polite">
          <h3 className="sr-only">{p.lastOutcome}</h3>
          <Outcome event={last} />
        </div>
      )}
      {dialog}
    </Card>
  );
}
