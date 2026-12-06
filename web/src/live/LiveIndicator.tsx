// The live status in the header, and the banner every site screen shows
// while what it displays may not be current.

import { cn } from "@/lib/utils";

import { Notice } from "../app/Notice";
import { copy } from "../copy";
import { DEMO } from "../demo/mode";
import { useLive, type Live } from "./LiveProvider";

function offLabel({ status }: Live): string {
  if (status === "unavailable") return copy.live.unavailable;
  if (status === "connecting") return copy.live.connecting;
  if (status === "live") return copy.live.updating;
  return copy.live.notLive;
}

// `live--on` / `live--off` stay as hooks (the e2e waits for `.live--on`).
// Live is shown in the action colour: green is reserved for verdicts.
const pill = "inline-flex items-center gap-2 rounded-full border px-2.5 py-1 text-xs font-medium whitespace-nowrap";
const dot = "size-2 rounded-full";

export function LiveIndicator() {
  const live = useLive();
  if (DEMO && live.status === "demo") {
    return (
      <span className={cn("live live--demo", pill, "border-dashed text-foreground")} title={copy.demo.liveHint}>
        <span className={cn(dot, "bg-primary")} aria-hidden="true" />
        {copy.demo.live}
        <span className="sr-only">. {copy.demo.liveHint}</span>
      </span>
    );
  }
  if (live.current) {
    return (
      <span className={cn("live live--on", pill, "text-foreground")} title={copy.live.liveHint}>
        <span className={cn(dot, "bg-primary")} aria-hidden="true" />
        {copy.live.live}
      </span>
    );
  }
  return (
    <span className={cn("live live--off", pill, "border-dashed text-muted-foreground")} title={copy.live.notLiveHint}>
      <span className={cn(dot, "border-2 border-muted-foreground")} aria-hidden="true" />
      {offLabel(live)}
      <span className="sr-only">. {copy.live.notLiveHint}</span>
    </span>
  );
}

export function NotLiveBanner() {
  const { status, current } = useLive();
  if (current || status === "revoked") return null;
  // Announced (alert) when something went wrong; while (re)connecting or
  // reloading it is only shown, so every page load is not read out.
  const loud = status === "stale" || status === "unavailable";
  const text =
    status === "unavailable"
      ? copy.live.bannerUnavailable
      : status === "stale"
        ? copy.live.bannerStale
        : status === "live"
          ? copy.live.bannerUpdating
          : copy.live.bannerConnecting;
  // `live-banner` stays as a hook (the e2e waits for it). Not live is a
  // problem shown with weight and a bar, never a safety colour.
  return (
    <Notice tone="problem" role={loud ? "alert" : undefined} className="live-banner">
      <p>{text}</p>
    </Notice>
  );
}
