// Plans or 3D: a single-choice toggle group (radios, one checked). The choice is remembered on this
// device; storage may be blocked, in which case Plans is the default.

import { BoxIcon, MapIcon } from "lucide-react";

import { ToggleGroup, ToggleGroupItem } from "@/components/ui/toggle-group";

import { copy } from "../copy";

export type MapView = "plans" | "3d";

export const VIEW_STORAGE_KEY = "permo.mapView";

export function readStoredView(): MapView {
  try {
    return window.localStorage.getItem(VIEW_STORAGE_KEY) === "3d" ? "3d" : "plans";
  } catch {
    return "plans";
  }
}

function storeView(v: MapView) {
  try {
    window.localStorage.setItem(VIEW_STORAGE_KEY, v);
  } catch {
    // Not remembered; the choice still applies to this visit.
  }
}

export function ViewSwitch({ value, onChange }: { value: MapView; onChange(v: MapView): void }) {
  return (
    <ToggleGroup
      type="single"
      variant="outline"
      aria-label={copy.map.viewSwitch}
      value={value}
      onValueChange={(v) => {
        // Pressing the chosen one again keeps it chosen.
        if (v !== "plans" && v !== "3d") return;
        storeView(v);
        onChange(v);
      }}
      className="bg-background"
    >
      <ToggleGroupItem value="plans" className="gap-1.5 px-3 font-semibold data-[state=on]:text-primary">
        <MapIcon aria-hidden="true" />
        {copy.map.viewPlans}
      </ToggleGroupItem>
      <ToggleGroupItem value="3d" className="gap-1.5 px-3 font-semibold data-[state=on]:text-primary">
        <BoxIcon aria-hidden="true" />
        {copy.map.view3dName}
      </ToggleGroupItem>
    </ToggleGroup>
  );
}
