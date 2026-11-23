// The props both map views (plans and 3D) take, so the screen can swap them.

import type { AreaView, PermitView, SpaceView, Verdict } from "../api/queries";

export interface MapViewProps {
  spaces: readonly SpaceView[];
  /** The level space id whose sheet alone is shown; null: all levels. */
  level: string | null;
  verdicts: ReadonlyMap<string, Verdict>;
  /** False: every room is grey "not current". */
  current: boolean;
  selected: string | null;
  onSelect(space: string): void;
  /** Already filtered to the drawn states. */
  permits: readonly PermitView[];
  areas: readonly AreaView[];
}
