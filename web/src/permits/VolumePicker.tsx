// Picks a volume for a permit or a closed area: a space of the site model
// (its shape exactly as `/model` sends it), or a numeric box in metres.
// Reports the chosen shape, or null while the choice is incomplete.

import { useEffect, useId, useRef, useState } from "react";

import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { NativeSelect } from "@/components/ui/native-select";
import { RadioGroup, RadioGroupItem } from "@/components/ui/radio-group";
import { cn } from "@/lib/utils";

import type { Shape } from "../api/events";
import { useModel, type SpaceView } from "../api/queries";
import { copy } from "../copy";

type Mode = "space" | "box";
const AXES = ["x", "y", "z"] as const;
type Axis = (typeof AXES)[number];
type BoxFields = Record<`${"min" | "max"}${Axis}`, string>;

/** A form section title (also the volume legend): small caps over a hairline. */
export const FORM_SECTION =
  "border-b border-hairline pb-1.5 text-xs font-bold tracking-[0.08em] text-muted-foreground uppercase";

const EMPTY_BOX: BoxFields = { minx: "", miny: "", minz: "", maxx: "", maxy: "", maxz: "" };

function num(s: string): number | null {
  if (s.trim() === "") return null;
  const n = Number(s);
  return Number.isFinite(n) ? n : null;
}

/** The box the fields describe, or null unless every field is a number and each max > min. */
export function boxOf(fields: BoxFields): Shape | null {
  const v = (k: keyof BoxFields) => num(fields[k]);
  const min = { x: v("minx"), y: v("miny"), z: v("minz") };
  const max = { x: v("maxx"), y: v("maxy"), z: v("maxz") };
  for (const a of AXES) {
    const lo = min[a];
    const hi = max[a];
    if (lo === null || hi === null || !(hi > lo)) return null;
  }
  return {
    type: "box",
    min: { x: min.x as number, y: min.y as number, z: min.z as number },
    max: { x: max.x as number, y: max.y as number, z: max.z as number },
  };
}

/** A space whose shape is exactly `shape`, if any. */
function spaceWithShape(shape: Shape, spaces: readonly SpaceView[]): SpaceView | undefined {
  const key = JSON.stringify(shape);
  return spaces.find((s) => JSON.stringify(s.shape) === key);
}

/** A volume in words: the space it is, a box's corners, or its kind of shape. */
export function describeVolume(shape: Shape, spaces: readonly SpaceView[]): string {
  const space = spaceWithShape(shape, spaces);
  if (space !== undefined) return space.name;
  if (shape.type === "box") {
    const p = (v: { x: number; y: number; z: number }) => `(${v.x}, ${v.y}, ${v.z})`;
    return copy.volume.describeBox(p(shape.min), p(shape.max));
  }
  return copy.volume.describeOther(shape.type);
}

export function VolumePicker({
  site,
  onChange,
}: {
  site: string;
  onChange(volume: Shape | null): void;
}) {
  const id = useId();
  const model = useModel(site);
  const spaces = model.data?.spaces ?? [];
  const [mode, setMode] = useState<Mode>("space");
  const [space, setSpace] = useState("");
  const [box, setBox] = useState<BoxFields>(EMPTY_BOX);
  const onChangeRef = useRef(onChange);
  useEffect(() => {
    onChangeRef.current = onChange;
  }, [onChange]);

  // A model refetch (pack or site change): the picked space's shape is
  // reported again from the current model, or null if the space is gone.
  const modelData = model.data;
  useEffect(() => {
    if (mode !== "space" || space === "" || modelData === undefined) return;
    onChangeRef.current(modelData.spaces.find((s) => s.id === space)?.shape ?? null);
  }, [modelData, mode, space]);

  function emit(nextMode: Mode, nextSpace: string, nextBox: BoxFields) {
    if (nextMode === "space") {
      onChange(spaces.find((s) => s.id === nextSpace)?.shape ?? null);
    } else {
      onChange(boxOf(nextBox));
    }
  }

  const boxTouched = Object.values(box).some((v) => v !== "");
  const boxInvalid = mode === "box" && boxTouched && boxOf(box) === null;

  return (
    <fieldset className="grid min-w-0 gap-4">
      <legend className={cn(FORM_SECTION, "mb-4 w-full")}>{copy.volume.legend}</legend>
      <RadioGroup
        name={`${id}-mode`}
        value={mode}
        className="flex flex-wrap gap-x-6 gap-y-2"
        onValueChange={(value) => {
          const next: Mode = value === "box" ? "box" : "space";
          setMode(next);
          emit(next, space, box);
        }}
      >
        <div className="flex items-center gap-2">
          <RadioGroupItem id={`${id}-space-mode`} value="space" />
          <Label htmlFor={`${id}-space-mode`} className="font-normal">
            {copy.volume.fromSpace}
          </Label>
        </div>
        <div className="flex items-center gap-2">
          <RadioGroupItem id={`${id}-box-mode`} value="box" />
          <Label htmlFor={`${id}-box-mode`} className="font-normal">
            {copy.volume.numericBox}
          </Label>
        </div>
      </RadioGroup>

      {mode === "space" && (
        <div className="grid gap-2">
          <Label htmlFor={`${id}-space`}>{copy.volume.space}</Label>
          <NativeSelect
            id={`${id}-space`}
            value={space}
            onChange={(e) => {
              setSpace(e.target.value);
              emit("space", e.target.value, box);
            }}
          >
            <option value="">{model.isPending ? copy.volume.loading : copy.volume.chooseSpace}</option>
            {spaces.map((s) => (
              <option key={s.id} value={s.id}>
                {s.name}
              </option>
            ))}
          </NativeSelect>
        </div>
      )}

      {mode === "box" && (
        <>
          <div className="grid grid-cols-3 gap-3">
            {(["min", "max"] as const).flatMap((end) =>
              AXES.map((axis) => {
                const key = `${end}${axis}` as const;
                return (
                  <div key={key} className="grid gap-2">
                    <Label htmlFor={`${id}-${key}`}>
                      {end === "min" ? copy.volume.min(axis) : copy.volume.max(axis)}
                    </Label>
                    <Input
                      id={`${id}-${key}`}
                      type="number"
                      inputMode="decimal"
                      step="any"
                      className="tabular-nums"
                      value={box[key]}
                      aria-invalid={boxInvalid || undefined}
                      aria-describedby={`${id}-box-hint`}
                      onChange={(e) => {
                        const next = { ...box, [key]: e.target.value };
                        setBox(next);
                        emit("box", space, next);
                      }}
                    />
                  </div>
                );
              }),
            )}
          </div>
          <p
            id={`${id}-box-hint`}
            className={
              boxInvalid
                ? // An input problem: weight and a bar, not a safety colour.
                  "border-l-4 border-foreground pl-2 text-sm font-semibold"
                : "text-xs text-muted-foreground"
            }
          >
            {boxInvalid ? copy.volume.boxInvalid : copy.volume.boxHint}
          </p>
        </>
      )}
    </fieldset>
  );
}
