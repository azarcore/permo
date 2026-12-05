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
  /**
   * Spaces served by a system some isolation holds now: marked "locked out"
   * (a padlock and a grey hatch, never a verdict colour) behind a "Show
   * isolations" toggle. Absent: none.
   */
  lockedOut?: ReadonlySet<string>;
  /**
   * Leaf spaces whose air is unsafe now: marked with a gas symbol and wavy
   * ink lines (never a verdict colour) behind a "Show unsafe air" toggle.
   * Absent: none.
   */
  unsafeAir?: ReadonlySet<string>;
}
