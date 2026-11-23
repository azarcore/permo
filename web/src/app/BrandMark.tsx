// The Permo mark: a blue permit tag (clipped corner, a punched hole) with a
// white "P" (docs/brand/permo-mark.svg). Next to the word "Permo" it is
// decorative; alone it is an image named "Permo".

import { cn } from "@/lib/utils";

import { copy } from "../copy";

export function BrandMark({
  size = 32,
  labelled = false,
  className,
}: {
  /** Width and height in px (at least 16). */
  size?: number;
  /** True when no "Permo" text is beside it: the mark itself is named. */
  labelled?: boolean;
  className?: string;
}) {
  const a11y = labelled ? { role: "img", "aria-label": copy.appName } : { "aria-hidden": true };
  return (
    <svg
      xmlns="http://www.w3.org/2000/svg"
      viewBox="0 0 64 64"
      width={size}
      height={size}
      className={cn("shrink-0", className)}
      {...a11y}
    >
      <path d="M22 6H50a6 6 0 0 1 6 6v40a6 6 0 0 1-6 6H14a6 6 0 0 1-6-6V20Z" fill="#2563EB" />
      <circle cx="19" cy="19" r="3" fill="#fff" />
      <path
        d="M28 46V22h8a7 7 0 0 1 0 14h-8"
        fill="none"
        stroke="#fff"
        strokeWidth="6"
        strokeLinecap="round"
        strokeLinejoin="round"
      />
    </svg>
  );
}
