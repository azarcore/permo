// Every user-facing string lives here (plain, short English) so wording can
// be reviewed in one place and translated later.

/** "2 minutes", "45 seconds": a wait the user can act on. */
function duration(seconds: number): string {
  const s = Math.max(1, Math.ceil(seconds));
  if (s < 60) return s === 1 ? "1 second" : `${s} seconds`;
  const m = Math.ceil(s / 60);
  return m === 1 ? "1 minute" : `${m} minutes`;
}

/** A pack role id ("site-admin") as shown to people ("site admin"). */
export function roleLabel(role: string): string {
  return role.replace(/[-_]+/g, " ");
}

export const copy = {
  appName: "Permo",

  errors: {
    network: "Can't reach the Permo server. Check your connection and try again.",
    generic: "Something went wrong. Try again.",
    notFound: "Not found, or you are not a member of this site.",
    forbidden: "Your roles do not allow this.",
    server: "The server had a problem. Try again shortly.",
    retry: "Try again",
  },

  signIn: {
    title: "Sign in",
    intro: "Sign in to see which spaces are safe for which work.",
    username: "Username",
    password: "Password",
    submit: "Sign in",
    submitting: "Signing in…",
    invalidCredentials: "Wrong username or password.",
    tooManyAttempts: (retryAfter?: number) =>
      retryAfter === undefined
        ? "Too many failed attempts. Wait a while, then try again."
        : `Too many failed attempts. Wait ${duration(retryAfter)}, then try again.`,
    sessionEnded: "You were signed out. Sign in again to continue.",
    signedOut: "You have signed out.",
  },

  sites: {
    title: "Your sites",
    loading: "Loading your sites…",
    none: "You are not a member of any site yet. Ask a site admin to add you.",
    rolesLabel: "Your roles",
    noRoles: "Member",
    noAccess: "You no longer have access to this site.",
  },

  shell: {
    skipToContent: "Skip to content",
    allSites: "All sites",
    siteLabel: "Site",
    nav: "Site sections",
    map: "Map",
    permits: "Permits",
    check: "Check here",
    overrides: "Overrides",
    account: "Account",
    signedInAs: (actor: string) => `Signed in as ${actor}`,
    signOut: "Sign out",
    loadingSite: "Loading site…",
  },

  live: {
    live: "Live",
    liveHint: "Live updates are connected.",
    connecting: "Connecting…",
    updating: "Updating…",
    notLive: "Not live",
    unavailable: "Site unavailable",
    notLiveHint: "Live updates are not connected. What you see may not be current.",
    bannerConnecting: "Connecting to live updates. What you see may not be current.",
    bannerUpdating: "Getting the latest data. What you see may not be current.",
    bannerStale: "Not live: no updates for a while. What you see may not be current. Reconnecting…",
    bannerUnavailable:
      "This site is unavailable right now. What you see may not be current. Permo keeps trying to reconnect.",
  },

  verdict: {
    green: "Allowed",
    conditional: "Allowed with controls",
    red: "Not allowed",
    unknown: "Not current",
  },

  map: {
    title: "Map",
    intro: "Which spaces are safe for which work, and why.",
    loading: "Loading the site…",
    workType: "Work type",
    noWorkTypes: "The site's rule packs define no work types.",
    time: "Time",
    now: "Now",
    pickTime: "Pick a time",
    at: "Date and time",
    level: "Show",
    allLevels: "All levels",
    other: "Other",
    wholeLevel: "whole level",
    spaces: "Spaces",
    selectHint: "Select a space to see why it has its colour.",
    spacesHint: "Use the arrow keys to move between spaces.",
    view3d: "3D view",
    view3dLoading: "Loading the 3D view…",
    view3dUnavailable: "The 3D view can't run on this device. Use the list of spaces.",
    view3dHint: "Drag to turn, scroll or pinch to zoom, tap a space to select it.",
    showPermits: "Permit volumes",
    showAreas: "Closed areas",
    legendPermit: "Permit volume (outline)",
    legendArea: "Closed area (dashed outline)",
    patternConditional: "striped",
    patternRed: "cross-hatched",
  },

  decision: {
    reasons: "Why",
    noReasons: "No reasons given.",
    source: "Source",
    controls: "Required controls",
    relatedPermits: "Related permits",
    related: "Also involved",
    evaluatedAt: (when: string) => `Decided by the server at ${when}`,
    notCurrent:
      "Not current: live updates are not connected, so this may have changed. Do not rely on it.",
  },

  placeholder: {
    comingSoon: "This screen is not built yet.",
  },
} as const;
