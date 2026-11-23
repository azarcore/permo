// The permit queue: the site's permits, live (the stream invalidates the
// list), as table rows (id, title, window, state), the open ones first.
// Open / Closed / All tabs (kept in `?show=`). The selected permit's row is
// highlighted and marked as the current page.

import { Link, useLocation, useSearchParams } from "react-router";

import { Badge } from "@/components/ui/badge";
import { Card } from "@/components/ui/card";
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from "@/components/ui/table";
import { Tabs, TabsContent, TabsList, TabsTrigger } from "@/components/ui/tabs";
import { cn } from "@/lib/utils";

import { userMessage } from "../api/client";
import { usePermits, type PermitView } from "../api/queries";
import { ErrorNotice } from "../app/Notice";
import { paths } from "../app/paths";
import { ID_PILL, SOFT_CARD } from "../app/soft";
import { copy, stateName } from "../copy";
import { whenShort } from "./format";
import { ENDED_STATES, lifecycle } from "./lifecycle";
import { usePermitTitle } from "./usePermitTitle";

type Group = "open" | "closed" | "all";
const GROUPS: readonly Group[] = ["open", "closed", "all"];

function groupOf(value: string | null): Group {
  return GROUPS.find((g) => g === value) ?? "open";
}

function windowText(p: PermitView): string {
  const end = p.window.end;
  return end == null
    ? copy.permits.windowFrom(whenShort(p.window.start))
    : copy.permits.windowText(whenShort(p.window.start), whenShort(end));
}

export function PermitList({
  site,
  selected,
  className,
}: {
  site: string;
  /** The permit open beside the list, if any. */
  selected?: string;
  className?: string;
}) {
  const [params, setParams] = useSearchParams();
  const { search } = useLocation();
  const permits = usePermits(site);
  const title = usePermitTitle(site);
  const group = groupOf(params.get("show"));

  const shown = (permits.data ?? [])
    .filter((p) => (group === "all" ? true : (group === "closed") === ENDED_STATES.has(p.state)))
    // Open permits first; the server's order within each group.
    .map((p, i) => ({ p, i }))
    .sort((a, b) => Number(ENDED_STATES.has(a.p.state)) - Number(ENDED_STATES.has(b.p.state)) || a.i - b.i)
    .map(({ p }) => p);

  const setGroup = (value: string) =>
    setParams(
      (prev) => {
        const next = new URLSearchParams(prev);
        if (value === "open") next.delete("show");
        else next.set("show", value);
        return next;
      },
      { replace: true },
    );

  const body = (
    <>
      {permits.isPending && <p className="px-4 py-8 text-center text-sm text-muted-foreground">{copy.permits.loading}</p>}
      {permits.isError && (
        <div className="p-3">
          <ErrorNotice message={userMessage(permits.error)} onRetry={() => void permits.refetch()} />
        </div>
      )}
      {permits.data !== undefined &&
        (shown.length === 0 ? (
          <p className="px-4 py-8 text-center text-sm text-muted-foreground">{copy.permits.none}</p>
        ) : (
          <Table aria-label={copy.permits.listLabel}>
            <TableHeader>
              <TableRow className="hover:bg-transparent">
                <TableHead className="h-9 pl-4 text-xs text-muted-foreground">{copy.permits.colId}</TableHead>
                <TableHead className="h-9 pr-4 text-right text-xs text-muted-foreground">
                  {copy.permits.colState}
                </TableHead>
              </TableRow>
            </TableHeader>
            <TableBody>
              {shown.map((p) => {
                const { mark } = lifecycle(p.state);
                const isSelected = p.id === selected;
                return (
                  <TableRow
                    key={p.id}
                    data-state={isSelected ? "selected" : undefined}
                    // The id link stretches over the whole row.
                    className="group relative hover:bg-tile data-[state=selected]:bg-accent data-[state=selected]:shadow-[inset_3px_0_0_var(--primary)]"
                  >
                    <TableCell className="py-3 pl-4 align-top whitespace-normal">
                      <div className="grid justify-items-start gap-1">
                        {/* On the selected row's blue tint the pill turns white, to stand out. */}
                        <Badge asChild variant="outline" className={cn(ID_PILL, "group-data-[state=selected]:bg-card")}>
                          <Link
                            to={{ pathname: paths.permit(site, p.id), search }}
                            aria-current={isSelected ? "page" : undefined}
                            className="after:absolute after:inset-0"
                          >
                            {p.id}
                          </Link>
                        </Badge>
                        <span className="text-sm leading-snug font-bold">{title(p)}</span>
                        <span className="text-xs text-muted-foreground">{windowText(p)}</span>
                      </div>
                    </TableCell>
                    <TableCell className="py-3 pr-4 text-right align-top whitespace-normal">
                      <Badge
                        variant={mark === null ? "secondary" : "outline"}
                        // A side state (blocked, suspended, ...) is a dashed mark, not a colour.
                        className={cn("whitespace-normal", mark !== null && "border-dashed border-muted-foreground/60")}
                      >
                        {stateName(p.state)}
                      </Badge>
                    </TableCell>
                  </TableRow>
                );
              })}
            </TableBody>
          </Table>
        ))}
    </>
  );

  return (
    <Card className={cn(SOFT_CARD, "min-w-0 gap-0 overflow-hidden py-0", className)}>
      <Tabs value={group} onValueChange={setGroup} className="gap-0">
        <div className="border-b border-hairline p-3">
          <TabsList aria-label={copy.permits.show} className="w-full">
            {GROUPS.map((g) => (
              <TabsTrigger key={g} value={g}>
                {copy.permits[g]}
              </TabsTrigger>
            ))}
          </TabsList>
        </div>
        {/* Only the active tab's panel is rendered. */}
        {GROUPS.map((g) => (
          <TabsContent key={g} value={g}>
            {body}
          </TabsContent>
        ))}
      </Tabs>
    </Card>
  );
}
