// The overrides report: every emergency override on the site, current and
// past, newest first, exactly as the server reports them (whether one is
// in effect is the server's `active`). Site admins and area authorities
// only: the nav hides it from other roles, and the server's 403 is shown as
// "not available for your role".

import { useMemo } from "react";
import { Link, useParams } from "react-router";

import { Badge } from "@/components/ui/badge";
import { Card } from "@/components/ui/card";
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from "@/components/ui/table";
import { cn } from "@/lib/utils";

import { ApiError, userMessage } from "../api/client";
import { useOverrides, useSiteName, type OverrideReportRow } from "../api/queries";
import { ErrorNotice, Notice } from "../app/Notice";
import { PageHeader } from "../app/PageHeader";
import { paths } from "../app/paths";
import { copy } from "../copy";
import { ActorName } from "../people/ActorName";
import { whenShort } from "../permits/format";

/** Newest first by `signed_at` (an unparseable time sorts last). */
function newestFirst(rows: readonly OverrideReportRow[]): OverrideReportRow[] {
  const t = (r: OverrideReportRow) => {
    const ms = Date.parse(r.signed_at);
    return Number.isNaN(ms) ? -Infinity : ms;
  };
  return [...rows].sort((a, b) => t(b) - t(a));
}

export function OverridesReport() {
  const { site = "" } = useParams();
  const siteName = useSiteName(site);
  const overrides = useOverrides(site);
  const rows = useMemo(() => newestFirst(overrides.data ?? []), [overrides.data]);
  const forbidden = overrides.error instanceof ApiError && overrides.error.status === 403;

  return (
    <section className="grid gap-6" aria-labelledby="overrides-title">
      <PageHeader
        titleId="overrides-title"
        eyebrow={siteName}
        title={copy.overrides.title}
        subtitle={overrides.isSuccess ? copy.overrides.intro : undefined}
      />

      {overrides.isPending && <p className="text-sm text-muted-foreground">{copy.overrides.loading}</p>}
      {forbidden && <Notice>{copy.overrides.forbidden}</Notice>}
      {overrides.isError && !forbidden && (
        <ErrorNotice message={userMessage(overrides.error)} onRetry={() => void overrides.refetch()} />
      )}

      {overrides.isSuccess && (
        <Card className="gap-0 overflow-hidden rounded-2xl border-hairline py-0 shadow-none">
          {rows.length === 0 ? (
            <p className="px-5 py-8 text-center text-sm text-muted-foreground">{copy.overrides.none}</p>
          ) : (
            <Table aria-label={copy.overrides.tableLabel}>
              <TableHeader>
                <TableRow className="hover:bg-transparent">
                  {[
                    copy.overrides.colPermit,
                    copy.overrides.colBy,
                    copy.overrides.colReason,
                    copy.overrides.colCategory,
                    copy.overrides.colSignedAt,
                    copy.overrides.colExpires,
                    copy.overrides.colActive,
                  ].map((h, i) => (
                    <TableHead key={h} scope="col" className={cn("h-10 text-xs text-muted-foreground", i === 0 && "pl-5")}>
                      {h}
                    </TableHead>
                  ))}
                </TableRow>
              </TableHeader>
              <TableBody>
                {rows.map((r) => (
                  // An override in effect: a red bar and the "In effect" badge
                  // (the emergency override, with its word, never colour alone).
                  <TableRow
                    key={`${r.permit}-${r.signed_at}`}
                    className={cn(r.active && "shadow-[inset_4px_0_0_var(--emergency)]")}
                  >
                    <TableCell className="py-3 pl-5 align-top">
                      <Badge asChild variant="outline" className="rounded-[10px] border-transparent bg-pill px-2.5 py-1 font-mono font-bold text-primary">
                        <Link to={paths.permit(site, r.permit)}>{r.permit}</Link>
                      </Badge>
                    </TableCell>
                    <TableCell className="py-3 align-top">
                      <ActorName id={r.by} />
                    </TableCell>
                    <TableCell className="min-w-56 py-3 align-top whitespace-normal [overflow-wrap:anywhere]">
                      {r.reason}
                    </TableCell>
                    <TableCell className="py-3 align-top">{r.category}</TableCell>
                    <TableCell className="py-3 align-top text-muted-foreground">
                      <time dateTime={r.signed_at}>{whenShort(r.signed_at)}</time>
                    </TableCell>
                    <TableCell className="py-3 align-top text-muted-foreground">
                      <time dateTime={r.expires_at}>{whenShort(r.expires_at)}</time>
                    </TableCell>
                    <TableCell className="py-3 pr-5 align-top">
                      {r.active ? (
                        <Badge className="border-transparent bg-emergency font-bold text-white">
                          <span aria-hidden="true">!</span>
                          {copy.overrides.active}
                        </Badge>
                      ) : (
                        <span className="text-muted-foreground">{copy.overrides.ended}</span>
                      )}
                    </TableCell>
                  </TableRow>
                ))}
              </TableBody>
            </Table>
          )}
        </Card>
      )}
    </section>
  );
}
