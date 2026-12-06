// A leaf space's air in words ("Unsafe air: Flammable gas", "Clear until
// …", "Test expired at …" (also once a clear space's pass runs out by the
// client's clock), "Never tested"), and "Air here" on Check here:
// the air of the chosen space (each room of a chosen level) with "Report
// gas" in two steps. A floor (a level or the site) the server lists is
// said as its floor marking: the chosen level's own, and an unsafe one
// above the chosen room. Unsafe air is said with an ink bar and weight, never a
// verdict colour. While the gas view is loading, or when it could not be
// read, it says so: it never shows clear or never tested from no data.

import { Card } from "@/components/ui/card";
import { cn } from "@/lib/utils";

import { userMessage } from "../api/client";
import type { GasView, SpaceAtmosphereView, SpaceView, useGas } from "../api/queries";
import { ErrorNotice } from "../app/Notice";
import { useNow } from "../app/useNow";
import { SOFT_CARD } from "../app/soft";
import { copy } from "../copy";
import { whenShort } from "../permits/format";
import { hazardWords } from "../outcome/phrases";
import { atmospheresIn, floorIds, gasName, gasNames, passExpired, unsafeGases } from "./model";
import { ReportGas } from "./ReportGas";

/** The air of one leaf space: its state, and for unsafe air what made it so. */
export function AtmosphereStatus({
  atmosphere: a,
  view,
  detail = false,
}: {
  atmosphere: SpaceAtmosphereView;
  view: GasView;
  /** Also the hazards, since when and the tests and reports behind unsafe air. */
  detail?: boolean;
}) {
  const g = copy.gas;
  // The server said clear when it answered; once the pass has run out by
  // the client's clock, it is expired (no event refreshes the view).
  const now = useNow();
  const state = a.state === "clear" && passExpired(a.until, now) ? "expired" : a.state;
  switch (state) {
    case "unsafe": {
      const names = gasNames(view);
      const gases = unsafeGases(view, a)
        .map((id) => gasName(names, id))
        .join(", ");
      return (
        <div className="grid gap-0.5">
          <p className="border-l-4 border-foreground pl-2 font-extrabold">{g.unsafeGases(gases)}</p>
          {detail && (
            <p className="text-xs text-muted-foreground">
              {a.tags.length > 0 && <>{g.unsafeHazards(a.tags.map(hazardWords).join(", "))} </>}
              {a.since != null && <>{g.unsafeSince(whenShort(a.since))} · </>}
              {g.unsafeFrom(a.sources.join(", "))}
            </p>
          )}
        </div>
      );
    }
    case "clear":
      return <p>{g.clearUntil(a.until == null ? g.untilUnknown : whenShort(a.until))}</p>;
    case "expired":
      return (
        <p className="font-semibold">{g.expiredAt(a.until == null ? g.untilUnknown : whenShort(a.until))}</p>
      );
    case "never_tested":
      return <p className="text-muted-foreground">{g.neverTested}</p>;
  }
  // A state this client does not know: never read as clear.
  return <p className="font-semibold">{String(state)}</p>;
}

/** Check here's "Air here": the chosen space's air and "Report gas". */
export function AirHere({
  site,
  gas,
  space,
  spaces,
  member,
}: {
  site: string;
  gas: ReturnType<typeof useGas>;
  space: SpaceView;
  spaces: readonly SpaceView[];
  member: boolean;
}) {
  const view = gas.data;
  const failed = gas.isError ? (
    <ErrorNotice
      message={`${copy.gas.loadFailed} ${userMessage(gas.error)}`}
      onRetry={() => void gas.refetch()}
    />
  ) : null;
  if (view === undefined) {
    return failed ?? <p className="text-sm text-muted-foreground">{copy.gas.hereLoading}</p>;
  }
  const names = new Map(spaces.map((s) => [s.id, s.name]));
  const here = atmospheresIn(view, space.id, spaces);
  const floors = floorIds(spaces);
  const many = here.length > 1 || (here.length === 1 && here[0]?.space !== space.id);
  const canReport = member && view.gases.length > 0;
  // A space with no leaf of the model in it, and nothing to report from: nothing to say.
  if (here.length === 0 && !canReport) return failed;
  return (
    <Card role="region" aria-labelledby="check-air" className={cn(SOFT_CARD, "gap-3 p-5")}>
      <h2 id="check-air" className="text-base leading-tight font-extrabold tracking-[-0.02em]">
        {copy.gas.here}
      </h2>
      {/* Old data after a failed refetch: kept, with the failure shown. */}
      {failed}
      {here.length > 0 && (
        <ul className="grid gap-2">
          {here.map((a) => (
            <li key={a.space} className="grid gap-0.5 rounded-xl bg-tile px-3.5 py-2.5 text-sm">
              {(many || floors.has(a.space)) && (
                <p className="font-bold">
                  {names.get(a.space) ?? a.space}
                  {floors.has(a.space) && ` · ${copy.gas.floorMarking}`}
                </p>
              )}
              <AtmosphereStatus atmosphere={a} view={view} />
            </li>
          ))}
        </ul>
      )}
      {/* One fixed place, also once the space turns unsafe, so an open signing and its outcome survive the refetch. */}
      {canReport && <ReportGas site={site} gases={view.gases} space={space.id} twoStep />}
    </Card>
  );
}
