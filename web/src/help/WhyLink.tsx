// The small "Why?" beside a refusal, a blocked step or a reason line. Quiet
// ink, never a safety colour, and never in front of the verdict: it opens
// the help sheet only when tapped.

import { cn } from "@/lib/utils";

import { copy } from "../copy";
import { HelpSheet, type HelpSheetProps } from "./HelpSheet";

export function WhyLink({ className, ...props }: HelpSheetProps & { className?: string }) {
  return (
    <HelpSheet {...props}>
      <button
        type="button"
        className={cn(
          "why-link inline-flex min-h-11 min-w-11 shrink-0 items-center justify-center rounded-md px-1.5 text-sm font-semibold text-primary underline-offset-4 outline-none hover:underline focus-visible:ring-[3px] focus-visible:ring-ring md:min-h-8 md:min-w-0",
          className,
        )}
      >
        {copy.help.why}
      </button>
    </HelpSheet>
  );
}
