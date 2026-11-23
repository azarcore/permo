// Notices in plain words. A problem is shown with weight, a bar and an ink
// "!" — never a safety colour (red is for verdicts and the emergency
// override only); information is a quiet grey tile.

import type { ReactNode } from "react";

import { Button } from "@/components/ui/button";
import { Card } from "@/components/ui/card";
import { cn } from "@/lib/utils";

import { copy } from "../copy";

/** The ink "!" in front of a problem. */
export function ProblemIcon() {
  return (
    <span
      className="grid size-5 shrink-0 place-items-center rounded-full bg-foreground text-xs font-bold text-background"
      aria-hidden="true"
    >
      !
    </span>
  );
}

/**
 * A short notice: `problem` (a bar and "!") or `info` (a grey box).
 * `role` is the caller's: alert for what went wrong, status for what is
 * worth announcing, none for text that is simply on the page.
 */
export function Notice({
  tone = "info",
  role,
  className,
  children,
}: {
  tone?: "info" | "problem";
  role?: "alert" | "status";
  className?: string;
  children: ReactNode;
}) {
  if (tone === "info") {
    return (
      <div role={role} className={cn("rounded-2xl bg-tile px-4 py-3.5 text-sm font-medium", className)}>
        {children}
      </div>
    );
  }
  return (
    <div
      role={role}
      className={cn("flex gap-3 rounded-2xl border border-hairline border-l-4 border-l-foreground bg-card px-4 py-3.5 text-sm", className)}
    >
      <ProblemIcon />
      <div className="grid min-w-0 gap-1 font-semibold">{children}</div>
    </div>
  );
}

/** A failed request: an alert Card with the message and a retry button. */
export function ErrorNotice({
  message,
  onRetry,
  className,
}: {
  message: string;
  onRetry: () => void;
  className?: string;
}) {
  return (
    <Card
      role="alert"
      className={cn("flex-row items-start gap-3 rounded-2xl border-hairline border-l-4 border-l-foreground px-5 py-4 shadow-none", className)}
    >
      <ProblemIcon />
      <div className="grid min-w-0 gap-3">
        <p className="text-sm font-semibold">{message}</p>
        <Button type="button" variant="outline" size="sm" className="w-fit" onClick={onRetry}>
          {copy.errors.retry}
        </Button>
      </div>
    </Card>
  );
}
