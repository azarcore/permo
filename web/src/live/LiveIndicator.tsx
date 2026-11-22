// The live status in the header, and the banner every site screen shows
// while what it displays may not be current.

import { copy } from "../copy";
import { useLive, type Live } from "./LiveProvider";

function offLabel({ status }: Live): string {
  if (status === "unavailable") return copy.live.unavailable;
  if (status === "connecting") return copy.live.connecting;
  if (status === "live") return copy.live.updating;
  return copy.live.notLive;
}

export function LiveIndicator() {
  const live = useLive();
  if (live.current) {
    return (
      <span className="live live--on" title={copy.live.liveHint}>
        <span className="live__dot" aria-hidden="true" />
        {copy.live.live}
      </span>
    );
  }
  return (
    <span className="live live--off" title={copy.live.notLiveHint}>
      <span className="live__dot" aria-hidden="true" />
      {offLabel(live)}
      <span className="visually-hidden">. {copy.live.notLiveHint}</span>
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
  return (
    <div className="notice notice--error live-banner" role={loud ? "alert" : undefined}>
      <span className="notice__icon" aria-hidden="true">
        !
      </span>
      <p>{text}</p>
    </div>
  );
}
