// URL builders for the app routes (dynamic segments URL-encoded).

const seg = encodeURIComponent;

export const paths = {
  signIn: "/sign-in",
  sites: "/",
  map: (site: string) => `/sites/${seg(site)}/map`,
  permits: (site: string) => `/sites/${seg(site)}/permits`,
  permit: (site: string, permit: string) => `/sites/${seg(site)}/permits/${seg(permit)}`,
  check: (site: string) => `/sites/${seg(site)}/check`,
  overrides: (site: string) => `/sites/${seg(site)}/overrides`,
};

/** Where to go after sign-in: only same-app paths (no `//host`, no URLs). */
export function safeNext(next: string | null): string {
  if (next === null || !next.startsWith("/") || next.startsWith("//") || next.includes("\\")) {
    return paths.sites;
  }
  return next.startsWith(paths.signIn) ? paths.sites : next;
}
