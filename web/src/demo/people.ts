// The sample people listed on the demo's sign-in screen.

import { useEffect, useState } from "react";

import { demoPeople, type DemoPerson } from "./adapter";

/** undefined while loading; empty when the demo data is missing. */
export function useDemoPeople(): DemoPerson[] | undefined {
  const [people, setPeople] = useState<DemoPerson[] | undefined>(undefined);
  useEffect(() => {
    let cancelled = false;
    void demoPeople().then((list) => {
      if (!cancelled) setPeople(list);
    });
    return () => {
      cancelled = true;
    };
  }, []);
  return people;
}
