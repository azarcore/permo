// URL builders for the app routes (dynamic segments URL-encoded).

const seg = encodeURIComponent;

export const paths = {
  signIn: "/sign-in",
  sites: "/",
  /** The site home: the Overview. */
  overview: (site: string) => `/sites/${seg(site)}`,
  map: (site: string) => `/sites/${seg(site)}/map`,
  permits: (site: string) => `/sites/${seg(site)}/permits`,
  permit: (site: string, permit: string) => `/sites/${seg(site)}/permits/${seg(permit)}`,
  check: (site: string) => `/sites/${seg(site)}/check`,
  overrides: (site: string) => `/sites/${seg(site)}/overrides`,
  me: (site: string) => `/sites/${seg(site)}/me`,
  areas: (site: string) => `/sites/${seg(site)}/areas`,
  isolations: (site: string) => `/sites/${seg(site)}/isolations`,
  gas: (site: string) => `/sites/${seg(site)}/gas`,
  people: (site: string) => `/sites/${seg(site)}/people`,
  help: (site: string) => `/sites/${seg(site)}/help`,
  helpArticle: (site: string, article: string) => `/sites/${seg(site)}/help/${seg(article)}`,
};

/** Navigation state the map reads with `?space=`: a fresh pick re-selects its room. */
export interface SpacePickState {
  spacePick: number;
}

/** The map with `space` selected; `keep` holds query parameters to keep (the question). */
export function mapSpacePath(site: string, space: string, keep: URLSearchParams = new URLSearchParams()): string {
  const q = new URLSearchParams(keep);
  q.set("space", space);
  return `${paths.map(site)}?${q.toString()}`;
}

/** C0 control characters or DEL (URL parsers silently strip some). */
function hasControlChars(s: string): boolean {
  for (let i = 0; i < s.length; i++) {
    const c = s.charCodeAt(i);
    if (c <= 0x1f || c === 0x7f) return true;
  }
  return false;
}

/**
 * Where to go after sign-in: a path of this app only. The target must be
 * a plain absolute path that resolves to the same origin; anything else
 * (`//host`, `/\host`, control characters, schemes, the sign-in screen
 * itself) falls back to the site picker.
 */
export function safeNext(next: string | null, origin: string = window.location.origin): string {
  if (next === null || !next.startsWith("/") || next.includes("\\") || hasControlChars(next)) {
    return paths.sites;
  }
  let url: URL;
  try {
    url = new URL(next, origin);
  } catch {
    return paths.sites;
  }
  if (url.origin !== new URL(origin).origin) return paths.sites;
  if (url.pathname === paths.signIn || url.pathname.startsWith(`${paths.signIn}/`)) {
    return paths.sites;
  }
  return url.pathname + url.search + url.hash;
}
