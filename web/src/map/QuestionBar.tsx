// The map's question, as one sentence: "Can I do [work type] [right now]?".
// Each blank is a button that opens a small popover: the work type opens a
// list; the time offers "Right now" or "At a time", and an optional end.
// The end is only sent when the user sets one (absent: open-ended). The
// sentence is the content of the page's h1 (see MapScreen).

import { CheckIcon, ChevronDownIcon } from "lucide-react";
import { useId, useState } from "react";

import { Button } from "@/components/ui/button";
import { Checkbox } from "@/components/ui/checkbox";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { Popover, PopoverContent, PopoverTrigger } from "@/components/ui/popover";
import { RadioGroup, RadioGroupItem } from "@/components/ui/radio-group";
import { Separator } from "@/components/ui/separator";

import type { WorkTypeView } from "../api/queries";
import { NOW, toRfc3339 } from "../api/queries";
import { copy } from "../copy";
import { fromLocalInput, toLocalInput, whenShort } from "../permits/format";

const MINUTE = 60_000;

type Open = "work" | "time" | null;

/** A blank of the sentence: a blue-tinted pill button at heading size. */
const PICK =
  "ask__pick h-auto gap-1 rounded-xl border-transparent bg-pill px-2.5 py-0.5 align-baseline text-[length:inherit] leading-tight font-extrabold tracking-[-0.02em] text-primary shadow-none whitespace-normal hover:bg-accent hover:text-primary [&_svg:not([class*='size-'])]:size-4 md:[&_svg:not([class*='size-'])]:size-5";

export function QuestionBar({
  workTypes,
  workType,
  onWorkType,
  time,
  onTime,
  end,
  onEnd,
}: {
  workTypes: readonly WorkTypeView[];
  workType: string;
  onWorkType(id: string): void;
  /** NOW or an RFC 3339 time. */
  time: string;
  onTime(time: string): void;
  /** An RFC 3339 end the user picked; undefined: open-ended. */
  end: string | undefined;
  onEnd(end: string | undefined): void;
}) {
  const id = useId();
  const [open, setOpen] = useState<Open>(null);
  // "Set an end" is checked: the field is shown (it sends nothing while empty).
  const [endShown, setEndShown] = useState(end !== undefined);

  const picked = time !== NOW;
  const pickedAt = picked ? Date.parse(time) : NaN;
  const endAt = end === undefined ? NaN : Date.parse(end);
  const workName = workTypes.find((w) => w.id === workType)?.name ?? workType;
  const timeText =
    (picked ? copy.map.atShort(whenShort(time)) : copy.map.nowShort) +
    (end === undefined ? "" : `, ${copy.map.untilShort(whenShort(end))}`);

  const openChange = (which: Exclude<Open, null>) => (o: boolean) => setOpen(o ? which : null);

  return (
    <>
      {copy.map.questionLead}{" "}
      <Popover open={open === "work"} onOpenChange={openChange("work")}>
        <PopoverTrigger asChild>
          <Button variant="outline" className={PICK}>
            {workName}
            <ChevronDownIcon aria-hidden="true" className="opacity-60" />
          </Button>
        </PopoverTrigger>
        <PopoverContent
          role="group"
          aria-label={copy.map.workType}
          align="start"
          className="w-64 p-1.5"
        >
          <p className="px-2 pt-1 pb-1.5 text-xs font-medium text-muted-foreground">{copy.map.workType}</p>
          <ul className="ask__options grid gap-0.5">
            {workTypes.map((w) => (
              <li key={w.id}>
                <Button
                  variant="ghost"
                  aria-pressed={w.id === workType}
                  className="w-full justify-between font-normal aria-pressed:bg-accent aria-pressed:font-medium aria-pressed:text-accent-foreground"
                  onClick={() => {
                    onWorkType(w.id);
                    setOpen(null);
                  }}
                >
                  {w.name}
                  {w.id === workType && <CheckIcon aria-hidden="true" className="text-primary" />}
                </Button>
              </li>
            ))}
          </ul>
        </PopoverContent>
      </Popover>{" "}
      <Popover open={open === "time"} onOpenChange={openChange("time")}>
        <PopoverTrigger asChild>
          <Button variant="outline" className={PICK}>
            {timeText}
            <ChevronDownIcon aria-hidden="true" className="opacity-60" />
          </Button>
        </PopoverTrigger>
        <PopoverContent role="group" aria-label={copy.map.time} align="start" className="grid w-80 gap-4">
          <RadioGroup
            value={picked ? "at" : "now"}
            onValueChange={(v) =>
              onTime(v === "now" ? NOW : toRfc3339(Math.floor(Date.now() / MINUTE) * MINUTE))
            }
            className="gap-1"
          >
            <div className="flex min-h-9 items-center gap-2.5">
              <RadioGroupItem value="now" id={`${id}-now`} />
              <Label htmlFor={`${id}-now`} className="font-normal">
                {copy.map.now}
              </Label>
            </div>
            <div className="flex min-h-9 items-center gap-2.5">
              <RadioGroupItem value="at" id={`${id}-at`} />
              <Label htmlFor={`${id}-at`} className="font-normal">
                {copy.map.pickTime}
              </Label>
            </div>
          </RadioGroup>
          {picked && (
            <div className="grid gap-1.5">
              <Label htmlFor={`${id}-when`}>{copy.map.at}</Label>
              <Input
                id={`${id}-when`}
                type="datetime-local"
                value={Number.isNaN(pickedAt) ? "" : toLocalInput(pickedAt)}
                onChange={(e) => {
                  const at = fromLocalInput(e.target.value);
                  if (!Number.isNaN(at)) onTime(toRfc3339(at));
                }}
              />
            </div>
          )}
          <Separator />
          <div className="flex min-h-9 items-center gap-2.5">
            <Checkbox
              id={`${id}-set-end`}
              checked={endShown}
              onCheckedChange={(c) => {
                const on = c === true;
                setEndShown(on);
                if (!on) onEnd(undefined);
              }}
            />
            <Label htmlFor={`${id}-set-end`} className="font-normal">
              {copy.map.setEnd}
            </Label>
          </div>
          {endShown && (
            <div className="grid gap-1.5">
              <Label htmlFor={`${id}-until`}>{copy.map.until}</Label>
              <Input
                id={`${id}-until`}
                type="datetime-local"
                aria-describedby={`${id}-until-hint`}
                value={Number.isNaN(endAt) ? "" : toLocalInput(endAt)}
                onChange={(e) => {
                  const at = fromLocalInput(e.target.value);
                  onEnd(Number.isNaN(at) ? undefined : toRfc3339(at));
                }}
              />
              <p id={`${id}-until-hint`} className="text-xs text-muted-foreground">
                {copy.map.untilHint}
              </p>
            </div>
          )}
        </PopoverContent>
      </Popover>
      ?
    </>
  );
}
