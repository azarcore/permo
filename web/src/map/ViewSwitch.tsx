// Plans or 3D: two buttons, one pressed. The choice is remembered on this
// device; storage may be blocked, in which case Plans is the default.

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
  const choose = (v: MapView) => {
    storeView(v);
    onChange(v);
  };
  return (
    <div className="seg" role="group" aria-label={copy.map.viewSwitch}>
      <button type="button" className="seg__button" aria-pressed={value === "plans"} onClick={() => choose("plans")}>
        {copy.map.viewPlans}
      </button>
      <button type="button" className="seg__button" aria-pressed={value === "3d"} onClick={() => choose("3d")}>
        {copy.map.view3dName}
      </button>
    </div>
  );
}
