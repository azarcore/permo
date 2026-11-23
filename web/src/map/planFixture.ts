// Demo-shaped spaces for the plan tests: three levels, plant rooms, an
// office, a roof access room nested in a room, and one space on no level.

import type { Shape } from "../api/events";
import type { SpaceView } from "../api/queries";

export const box = (x0: number, y0: number, z0: number, x1: number, y1: number, z1: number): Shape => ({
  type: "box",
  min: { x: x0, y: y0, z: z0 },
  max: { x: x1, y: y1, z: z1 },
});

const space = (id: string, name: string, parent: string | null, level: boolean, shape: Shape): SpaceView =>
  ({ id, name, parent, level, tags: [], shape }) as SpaceView;

export const spaces: SpaceView[] = [
  space("L1", "Level 1", null, true, box(0, 0, 0, 60, 30, 4)),
  space("L1-plant", "Level 1 plant room", "L1", false, box(0, 0, 0, 10, 10, 4)),
  space("L2", "Level 2", null, true, box(0, 0, 4, 60, 30, 8)),
  space("L2-plant", "Level 2 plant room", "L2", false, box(0, 0, 4, 10, 10, 8)),
  space("L2-office", "Level 2 office", "L2", false, box(20, 0, 4, 40, 15, 8)),
  space("L2-desk", "Level 2 desk area", "L2-office", false, box(22, 2, 4, 30, 8, 8)),
  space("L3", "Level 3", null, true, box(0, 0, 8, 60, 30, 12)),
  space("L3-roof", "Roof access", "L3", false, box(50, 20, 8, 58, 28, 12)),
  space("L3-riser", "Riser", "L3", false, box(30, 10, 8, 30.3, 10.3, 12)),
  space("yard", "Gas yard", null, false, box(70, 0, 0, 80, 10, 3)),
];
