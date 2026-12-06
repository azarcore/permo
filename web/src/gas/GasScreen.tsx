// Gas tests: the air of every room (never tested, clear until a time,
// test expired, or unsafe with the gases that made it so) and of each
// floor (a level or the site) the server lists, as its floor marking, the gas tests and
// the reports of gas, newest first, and the gases with their safe limits.
// Everyone with a role at the site sees it and may report gas; recording a
// test is shown to gas testers (and site admins). Who may do what is the
// server's call: every action is signed and its recorded outcome shown.

import { useMemo } from "react";
import { useParams } from "react-router";

import { Card } from "@/components/ui/card";
import { cn } from "@/lib/utils";

import { userMessage } from "../api/client";
import { useGas, useModel, useSiteName, type GasView } from "../api/queries";
import { hasSiteRole, isGasTester, useSite } from "../api/sites";
import { ErrorNotice } from "../app/Notice";
import { PageHeader } from "../app/PageHeader";
import { IdPill, SOFT_CARD } from "../app/soft";
import { copy } from "../copy";
import { ActorName } from "../people/ActorName";
import { whenShort } from "../permits/format";
import { SECTION_TITLE } from "../permits/section";
import { GasTestForm } from "./GasTestForm";
import { floorIds, gasName, gasNames, safeRange } from "./model";
import { ReportGas } from "./ReportGas";
import { AtmosphereStatus } from "./SpaceAtmosphere";

export function GasScreen() {
  const { site = "" } = useParams();
  const siteName = useSiteName(site);
  const siteQuery = useSite(site);
  const gas = useGas(site);
  const model = useModel(site);
  const roles = siteQuery.data?.roles_of_caller;
  const tester = isGasTester(roles);
  const member = hasSiteRole(roles);

  const spaces = useMemo(() => model.data?.spaces ?? [], [model.data]);
  const spaceName = useMemo(() => {
    const byId = new Map(spaces.map((s) => [s.id, s.name]));
    return (id: string) => byId.get(id) ?? id;
  }, [spaces]);
  const view = gas.data;
  const floors = useMemo(() => floorIds(spaces), [spaces]);

  return (
    <section className="grid gap-6" aria-labelledby="gas-title">
      <PageHeader titleId="gas-title" eyebrow={siteName} title={copy.gas.title} subtitle={copy.gas.intro} />
      {gas.isPending && <p className="text-sm text-muted-foreground">{copy.gas.loading}</p>}
      {gas.isError && (
        <ErrorNotice message={`${copy.gas.loadFailed} ${userMessage(gas.error)}`} onRetry={() => void gas.refetch()} />
      )}

      {view !== undefined && (
        <div className="grid items-start gap-4 md:gap-6 xl:grid-cols-[minmax(0,3fr)_minmax(0,2fr)]">
          <div className="grid min-w-0 gap-6">
            <section className="grid gap-3" aria-labelledby="gas-spaces">
              <h2 id="gas-spaces" className={SECTION_TITLE}>
                {copy.gas.spaces}
              </h2>
              <Card className={cn(SOFT_CARD, "gap-0 overflow-hidden py-0")}>
                {view.spaces.length === 0 ? (
                  <p className="px-5 py-8 text-center text-sm text-muted-foreground">{copy.gas.noSpaces}</p>
                ) : (
                  <ul className="divide-y divide-hairline">
                    {view.spaces.map((a) => (
                      <li key={a.space} className="grid gap-1 px-5 py-3.5 text-sm">
                        <p className="font-bold">
                          {spaceName(a.space)}
                          {floors.has(a.space) && (
                            <span className="ml-2 rounded-lg bg-tile px-2 py-0.5 text-xs font-bold">
                              {copy.gas.floorMarking}
                            </span>
                          )}
                        </p>
                        <AtmosphereStatus atmosphere={a} view={view} detail />
                        {floors.has(a.space) && (
                          <p className="text-xs text-muted-foreground">{copy.gas.floorTestNote}</p>
                        )}
                        {a.latest_test != null && (
                          <p className="text-xs text-muted-foreground">{copy.gas.latestTest(a.latest_test)}</p>
                        )}
                      </li>
                    ))}
                  </ul>
                )}
              </Card>
            </section>
            <Tests view={view} spaceName={spaceName} />
            <Reports view={view} spaceName={spaceName} />
          </div>

          <div className="grid min-w-0 gap-4 md:gap-6">
            {view.gases.length === 0 && <p className="rounded-2xl bg-tile p-4 text-sm font-semibold">{copy.gas.noGases}</p>}
            {tester && view.gases.length > 0 && <GasTestForm site={site} view={view} spaces={spaces} />}
            {member && view.gases.length > 0 && (
              <Card className={cn(SOFT_CARD, "gap-4 p-5")}>
                <div className="grid gap-1">
                  <h2 className={SECTION_TITLE}>{copy.gas.report}</h2>
                  <p className="text-sm text-muted-foreground">{copy.gas.reportIntro}</p>
                </div>
                <ReportGas site={site} gases={view.gases} spaces={spaces} />
              </Card>
            )}
            {view.gases.length > 0 && (
              <section className="grid gap-3" aria-labelledby="gas-limits">
                <h2 id="gas-limits" className={SECTION_TITLE}>
                  {copy.gas.gases}
                </h2>
                <Card className={cn(SOFT_CARD, "gap-0 py-0")}>
                  <ul className="divide-y divide-hairline">
                    {view.gases.map((g) => (
                      <li key={g.id} className="flex flex-wrap justify-between gap-x-3 px-5 py-3 text-sm">
                        <span className="font-semibold">{g.name}</span>
                        <span className="text-muted-foreground">{safeRange(g)}</span>
                      </li>
                    ))}
                  </ul>
                </Card>
              </section>
            )}
          </div>
        </div>
      )}
    </section>
  );
}

function Tests({ view, spaceName }: { view: GasView; spaceName: (id: string) => string }) {
  const names = gasNames(view);
  const gasUnit = new Map(view.gases.map((g) => [g.id, g.unit]));
  // Newest first (the server lists them in log order).
  const tests = [...view.tests].reverse();
  return (
    <section className="grid gap-3" aria-labelledby="gas-tests">
      <h2 id="gas-tests" className={SECTION_TITLE}>
        {copy.gas.tests}
      </h2>
      <Card className={cn(SOFT_CARD, "gap-0 overflow-hidden py-0")}>
        {tests.length === 0 ? (
          <p className="px-5 py-8 text-center text-sm text-muted-foreground">{copy.gas.noTests}</p>
        ) : (
          <ul className="divide-y divide-hairline">
            {tests.map((t) => (
              <li key={t.id} className="grid gap-1 px-5 py-3.5 text-sm">
                <p className="flex flex-wrap items-center gap-2 font-bold">
                  <IdPill id={t.id} /> {spaceName(t.space)}
                  {/* The result in words with weight, never a verdict colour. */}
                  <span
                    className={cn(
                      "rounded-lg px-2 py-0.5 text-xs font-bold",
                      t.outcome.result === "fail" ? "bg-foreground text-background" : "bg-tile",
                    )}
                  >
                    {copy.gas.result[t.outcome.result] ?? t.outcome.result}
                  </span>
                </p>
                {t.outcome.result === "fail" && (
                  <p className="font-semibold">
                    {copy.gas.failedGases(t.outcome.failed.map((g) => gasName(names, g)).join(", "))}
                  </p>
                )}
                {t.outcome.result === "incomplete" && (
                  <p>{copy.gas.missingGases(t.outcome.missing.map((g) => gasName(names, g)).join(", "))}</p>
                )}
                <p className="text-muted-foreground">
                  {Object.entries(t.readings)
                    .map(([g, v]) => `${gasName(names, g)} ${v} ${gasUnit.get(g) ?? ""}`.trim())
                    .join(" · ")}
                </p>
                <p className="text-xs text-muted-foreground">
                  <time dateTime={t.tested_at}>{whenShort(t.tested_at)}</time> · {copy.gas.testedBy}{" "}
                  <ActorName id={t.tested_by} /> · {copy.gas.instrumentUsed}: {t.instrument}
                  {t.valid_until != null && <> · {copy.gas.clearUntil(whenShort(t.valid_until))}</>}
                </p>
              </li>
            ))}
          </ul>
        )}
      </Card>
    </section>
  );
}

function Reports({ view, spaceName }: { view: GasView; spaceName: (id: string) => string }) {
  const names = gasNames(view);
  const reports = [...view.reports].reverse();
  return (
    <section className="grid gap-3" aria-labelledby="gas-reports">
      <h2 id="gas-reports" className={SECTION_TITLE}>
        {copy.gas.reports}
      </h2>
      <Card className={cn(SOFT_CARD, "gap-0 overflow-hidden py-0")}>
        {reports.length === 0 ? (
          <p className="px-5 py-8 text-center text-sm text-muted-foreground">{copy.gas.noReports}</p>
        ) : (
          <ul className="divide-y divide-hairline">
            {reports.map((r) => (
              <li key={r.id} className="grid gap-1 px-5 py-3.5 text-sm">
                <p className="flex flex-wrap items-center gap-2 font-bold">
                  <IdPill id={r.id} /> {spaceName(r.space)}
                </p>
                <p className="font-semibold">{r.gases.map((g) => gasName(names, g)).join(", ")}</p>
                {r.note !== "" && <p>{r.note}</p>}
                <p className="text-xs text-muted-foreground">
                  <time dateTime={r.reported_at}>{whenShort(r.reported_at)}</time> · {copy.gas.reportedBy}{" "}
                  <ActorName id={r.reported_by} />
                </p>
              </li>
            ))}
          </ul>
        )}
      </Card>
    </section>
  );
}
