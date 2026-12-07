// The thin strip on every demo screen: sample data, nothing is saved, and
// Permo is not certified safety software (the README's notice, repeated).

import { copy } from "../copy";

export const REPO_URL = "https://github.com/azarcore/permo";

export function DemoBanner() {
  return (
    <aside
      aria-label={copy.demo.live}
      className="demo-banner flex flex-wrap items-center justify-center gap-x-3 gap-y-1 bg-foreground px-4 py-1.5 text-center text-xs font-medium text-background"
    >
      <p>{copy.demo.banner}</p>
      <p>{copy.demo.notCertified}</p>
      <a className="font-bold underline underline-offset-2" href={REPO_URL}>
        {copy.demo.bannerLink}
      </a>
    </aside>
  );
}
