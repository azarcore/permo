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

/** Signed actions (a statement's `action`) in plain words. */
const ACTION_LABELS: Record<string, string> = {
  request: "request permit",
  approve: "approve permit",
  reject: "reject permit",
  issue: "issue permit",
  suspend: "suspend permit",
  resume: "resume permit",
  complete: "complete work",
  close: "close permit",
  cancel: "cancel permit",
  handover: "hand over permit",
  accept_handover: "accept handover",
  withdraw_handover: "withdraw handover",
  confirm_control: "confirm control",
  override: "emergency override",
  activate_packs: "activate rule packs",
};

/** "approve" → "approve permit"; an action this client does not know, spaced out. */
export function actionLabel(action: string): string {
  return ACTION_LABELS[action] ?? action.replace(/[-_]+/g, " ");
}

/** Permit states (`permo_events::state_name`) in plain words. */
const STATE_LABELS: Record<string, string> = {
  draft: "a draft",
  requested: "requested",
  approved: "approved",
  approved_blocked: "approved but blocked by the safety check",
  active: "active",
  active_overridden: "active under an emergency override",
  suspended: "suspended",
  suspended_system: "suspended by the system",
  awaiting_close: "awaiting close",
  expired: "expired",
  closed: "closed",
  rejected: "rejected",
  cancelled: "cancelled",
};

/** "suspended_system" → "suspended by the system"; unknown states spaced out. */
export function stateLabel(state: string): string {
  return STATE_LABELS[state] ?? state.replace(/[-_]+/g, " ");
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
    until: "Until (optional)",
    untilHint: "Leave empty to include everything from then on.",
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
    patternUnknown: "dotted, dashed edges",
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

  sign: {
    title: (action: string) => `Sign: ${actionLabel(action)}`,
    intro: "Read the statement in full. Signing records that you confirm it.",
    loading: "Loading the statement…",
    loadFailed: "The statement could not be loaded.",
    statementLabel: "Statement text",
    statementMeta: (id: string, version: number, pack: string) =>
      `Statement ${id}, version ${version}, from ${pack}`,
    readAck: "I have read this statement",
    continue: "Continue",
    back: "Back to the statement",
    cancel: "Cancel",
    close: "Close",
    password: "Your password",
    passwordIntro: "Enter your password to sign. Your signature is recorded in the site log.",
    submit: "Sign",
    checking: "Checking your password…",
    sending: "Recording your signed action…",
    wrongPassword: "Wrong password. Try again.",
    tooManyAttempts: (retryAfter?: number) =>
      retryAfter === undefined
        ? "Too many failed attempts. Wait a while, then try again."
        : `Too many failed attempts. Wait ${duration(retryAfter)}, then try again.`,
    reauthenticate: "Your password confirmation expired. Enter your password again to sign.",
    missingStatement:
      "This site's rule packs define no statement for this action, so it can't be signed. Ask a site admin to check the packs.",
    readAgain: "Read the statement again",
    tryAgain: "Try again",
    retryNeedsPassword: "To try again, enter your password again.",
    outcomeUnknown:
      "The server did not confirm whether this was recorded. Check the permit before trying again.",
  },

  outcome: {
    done: "Done",
    doneState: (state: string) => `Done. The permit is now ${stateLabel(state)}.`,
    recorded: "This refusal is recorded in the site log.",
    unknownTitle: "The server refused this.",
    unknownCode: (code: string) => `Reason code: ${code}`,
    neededRoles: (roles: readonly string[]) => `Needed role: ${roles.map(roleLabel).join(" or ")}.`,
    noRole: "No role may take this step.",
    askAdmin: "Ask a site admin which role this needs.",
    fromState: (state: string) => `The permit is ${stateLabel(state)}.`,
    step: (transition: string) => `Requested step: ${actionLabel(transition)}.`,
    requiredControls: (kinds: readonly string[]) => `Required controls: ${kinds.join(", ")}.`,
    errors: {
      UnknownPermit: "This permit does not exist on this site.",
      UnknownPermitType: "The site's rule packs do not define this permit type.",
      Forbidden: "Your roles do not allow this.",
      InvalidTransition: "This step is not allowed in the permit's current state.",
      Blocked: "Not allowed: the safety check blocks this.",
      ControlsNotConfirmed: "Not allowed yet: the required controls are not all confirmed.",
      WindowTooLong: "The time window is longer than this permit type allows.",
      InvalidWindow: "The time window is not valid.",
      InvalidOverride: "This override is outside the site's override rules.",
      Site: "The site model does not allow this.",
      Registry: "The site's rule packs do not allow this.",
      Engine: "The safety engine could not evaluate this.",
      Geometry: "The volume is not valid.",
      UnknownArea: "This closed area does not exist.",
      LastAdmin: "The site must keep at least one site admin.",
      InvalidPack: "The rule packs could not be activated: they do not work together.",
      SignatureRequired:
        "The site's rule packs define no statement for this action, so it can't be signed.",
      StatementMismatch: "The statement changed. Please read it again.",
      ReauthenticationStale:
        "Your password confirmation was too old when the action was recorded. Try again.",
    } as Record<string, string>,
    hints: {
      InvalidOverride:
        "An override needs the override authority role, a reason, a category from the site's list and a duration within the site's limit.",
      ReauthenticationStale: "Sign promptly after entering your password.",
      SignatureRequired: "Ask a site admin to check the packs.",
    } as Record<string, string>,
  },

  placeholder: {
    comingSoon: "This screen is not built yet.",
  },
} as const;
