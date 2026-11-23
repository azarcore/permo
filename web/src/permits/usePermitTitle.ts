// A permit's title as the lists show it ("Hot work in the level 2 office"),
// from the catalog's work type names and the rooms its volume overlaps.

import { useCallback } from "react";

import { useCatalog, useModel, type PermitView } from "../api/queries";
import { localName } from "../copy";
import { roomsOverlapping } from "../map/plan";
import { permitTitle } from "./lifecycle";

export function usePermitTitle(site: string): (p: PermitView) => string {
  const catalog = useCatalog(site);
  const model = useModel(site);
  return useCallback(
    (p: PermitView) => {
      const work = catalog.data?.work_types.find((w) => w.id === p.work_type)?.name ?? localName(p.work_type);
      return permitTitle(work, roomsOverlapping(p.volume, model.data?.spaces ?? []), p.id);
    },
    [catalog.data, model.data],
  );
}
