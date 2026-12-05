// The client clock, re-read on a timer: for what the server decided at
// fetch time but time alone changes (a gas pass running out), which no
// event refreshes.

import { useEffect, useState } from "react";

/** How often the clock is re-read. */
export const NOW_TICK_MS = 15_000;

/** The current time (ms), updated every `NOW_TICK_MS`. */
export function useNow(): number {
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    const timer = setInterval(() => setNow(Date.now()), NOW_TICK_MS);
    return () => clearInterval(timer);
  }, []);
  return now;
}
