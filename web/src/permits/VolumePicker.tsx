// Picks a volume for a permit or a closed area: a space of the site model
// (its shape exactly as `/model` sends it), or a numeric box in metres.
// Reports the chosen shape, or null while the choice is incomplete.

import { useEffect, useId, useRef, useState } from "react";

import type { Shape } from "../api/events";
import { useModel, type SpaceView } from "../api/queries";
import { copy } from "../copy";

type Mode = "space" | "box";
const AXES = ["x", "y", "z"] as const;
type Axis = (typeof AXES)[number];
type BoxFields = Record<`${"min" | "max"}${Axis}`, string>;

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
    <fieldset className="volume-picker">
      <legend>{copy.volume.legend}</legend>
      <div className="volume-picker__modes">
        <label className="radio">
          <input
            type="radio"
            name={`${id}-mode`}
            checked={mode === "space"}
            onChange={() => {
              setMode("space");
              emit("space", space, box);
            }}
          />
          {copy.volume.fromSpace}
        </label>
        <label className="radio">
          <input
            type="radio"
            name={`${id}-mode`}
            checked={mode === "box"}
            onChange={() => {
              setMode("box");
              emit("box", space, box);
            }}
          />
          {copy.volume.numericBox}
        </label>
      </div>

      {mode === "space" && (
        <label className="field">
          <span>{copy.volume.space}</span>
          <select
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
          </select>
        </label>
      )}

      {mode === "box" && (
        <>
          <div className="volume-picker__box">
            {(["min", "max"] as const).flatMap((end) =>
              AXES.map((axis) => {
                const key = `${end}${axis}` as const;
                return (
                  <label key={key} className="field">
                    <span>{end === "min" ? copy.volume.min(axis) : copy.volume.max(axis)}</span>
                    <input
                      type="number"
                      inputMode="decimal"
                      step="any"
                      value={box[key]}
                      aria-invalid={boxInvalid || undefined}
                      aria-describedby={`${id}-box-hint`}
                      onChange={(e) => {
                        const next = { ...box, [key]: e.target.value };
                        setBox(next);
                        emit("box", space, next);
                      }}
                    />
                  </label>
                );
              }),
            )}
          </div>
          <p id={`${id}-box-hint`} className={boxInvalid ? "small field__error" : "muted small"}>
            {boxInvalid ? copy.volume.boxInvalid : copy.volume.boxHint}
          </p>
        </>
      )}
    </fieldset>
  );
}
