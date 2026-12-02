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

/** Every permit state (`permo_events::state_name`), in lifecycle order. */
export const PERMIT_STATES = [
  "draft",
  "requested",
  "approved",
  "approved_blocked",
  "active",
  "active_overridden",
  "suspended",
  "suspended_system",
  "awaiting_close",
  "expired",
  "closed",
  "rejected",
  "cancelled",
] as const;

/** Permit states as a label on their own (lists, detail). */
const STATE_NAMES: Record<string, string> = {
  draft: "Draft",
  requested: "Requested",
  approved: "Approved",
  approved_blocked: "Approved, blocked by the safety check",
  active: "Active",
  active_overridden: "Active under emergency override",
  suspended: "Suspended",
  suspended_system: "Suspended by the system",
  awaiting_close: "Awaiting close",
  expired: "Expired",
  closed: "Closed",
  rejected: "Rejected",
  cancelled: "Cancelled",
};

/** "awaiting_close" → "Awaiting close"; an unknown state, spaced out. */
export function stateName(state: string): string {
  return STATE_NAMES[state] ?? state.replace(/[-_]+/g, " ");
}

/** Permit transitions as button labels. */
const TRANSITION_BUTTONS: Record<string, string> = {
  request: "Request",
  approve: "Approve",
  reject: "Reject",
  issue: "Issue",
  suspend: "Suspend",
  resume: "Resume",
  complete: "Complete work",
  close: "Close permit",
  cancel: "Cancel permit",
  handover: "Hand over",
  accept_handover: "Accept handover",
  withdraw_handover: "Withdraw handover",
};

/** "accept_handover" → "Accept handover"; an unknown transition, spaced out. */
export function transitionButton(name: string): string {
  return TRANSITION_BUTTONS[name] ?? name.replace(/[-_]+/g, " ");
}

/** "core/hot-work" → "hot work" (the id part after the pack, spaced out). */
export function localName(id: string): string {
  return (id.split("/").pop() ?? id).replace(/[-_]+/g, " ");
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
    switchSite: "Switch site",
    workspace: "Workspace",
    overview: "Overview",
    areas: "Areas",
    breadcrumb: "Breadcrumb",
    search: "Find a permit or room",
    openSearch: "Search",
    searchPermits: "Permits",
    searchRooms: "Rooms",
    searchNone: "Nothing matches.",
    searchLoading: "Loading permits and rooms…",
    menu: "Menu",
    close: "Close",
    siteLabel: "Site",
    /** The sidebar's site card: "3 levels · 6 spaces". */
    siteStats: (levels: number, spaces: number) =>
      `${levels} ${levels === 1 ? "level" : "levels"} · ${spaces} ${spaces === 1 ? "space" : "spaces"}`,
    nav: "Site sections",
    map: "Map",
    permits: "Permits",
    check: "Check here",
    overrides: "Overrides",
    me: "Me",
    tabs: "Main sections",
    account: "Account",
    signedInAs: (name: string) => `Signed in as ${name}`,
    signOut: "Sign out",
    loadingSite: "Loading site…",
    siteRefreshFailed: (why: string) => `Could not refresh this site's details. ${why}`,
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
    subtitle: "The server's answer for every space. Select one to see why.",
    loading: "Loading the site…",
    workType: "Work type",
    noWorkTypes: "The site's rule packs define no work types.",
    time: "Time",
    now: "Right now",
    pickTime: "At a time",
    at: "Date and time",
    setEnd: "Set an end",
    until: "Until",
    untilHint: "Leave it off to include everything from then on.",
    questionLead: "Can I do",
    nowShort: "right now",
    atShort: (when: string) => `at ${when}`,
    untilShort: (when: string) => `until ${when}`,
    viewSwitch: "View",
    viewPlans: "Plans",
    view3dName: "3D",
    level: "Level",
    allLevels: "All levels",
    areasLink: "Areas",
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
    resetView: "Reset view",
    legendPermit: "Work under a permit (white block)",
    legendArea: "Closed area (dashed outline)",
    patternConditional: "striped",
    patternRed: "cross-hatched",
    patternUnknown: "dotted",
  },

  plan: {
    sheetLabel: (level: string) => `${level} plan`,
    roomLabel: (room: string, verdict: string) => `${room}, ${verdict}`,
    /** The short forms printed inside a room on the plan. */
    verdictWord: {
      green: "✓ Yes",
      conditional: "! With controls",
      red: "✕ No",
      unknown: "? Not current",
    },
    scaleBar: (metres: number) => `${metres} m`,
  },

  decision: {
    noReasons: "No reasons given.",
    source: "Source",
    controls: "Required controls",
    evaluatedAt: (when: string) => `Decided by the server at ${when}`,
    notCurrent:
      "Not current: live updates are not connected, so this may have changed. Do not rely on it.",
  },

  answer: {
    verdict: {
      green: "Yes",
      conditional: "Yes, with controls",
      red: "No, not right now",
      redPicked: "No, not at that time",
      unknown: "Not current",
    },
    details: "Details",
    reasonCount: (n: number) => `${n} reasons`,
    source: "Source",
    noReasons: "The server gave no reasons.",
    lastKnown: "Last known reasons (not current)",
    relatedPermits: "Permits involved",
    holds: "holds it.",
    someone: "Someone",
    plannedEnd: (when: string) => `Planned to end ${when}.`,
    controls: "Needed controls",
    answeredBy: (when: string) => `Answered by the Permo server at ${when}`,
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
    fromState: (state: string) => `When you signed, the permit was ${stateLabel(state)}.`,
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

  permits: {
    title: "Permits",
    intro: "Permits of this site, as the server holds them now.",
    loading: "Loading permits…",
    show: "Show",
    open: "Open",
    closed: "Closed",
    all: "All",
    none: "No permits here.",
    listLabel: "Permits",
    colId: "Permit",
    colState: "State",
    pickPermit: "Pick a permit",
    pickPermitHint: "Choose a permit from the list to see its progress, details and actions.",
    newPermit: "New permit",
    hideNew: "Hide the form",
    back: "All permits",
    heldBy: (name: string) => `Held by ${name}`,
    progress: "Progress",
    steps: { requested: "Requested", approved: "Approved", active: "Active", closed: "Closed" },
    stepState: { done: "done", current: "now", todo: "not yet", skipped: "skipped" },
    skippedMark: "skipped (override)",
    notApprovedMark: "not approved",
    approvedLabel: "Approved",
    approvedNo: "No",
    marks: {
      blocked: "blocked",
      overridden: "overridden",
      suspended: "suspended",
      suspended_system: "suspended by the system",
      closing: "closing",
      expired: "expired",
      rejected: "rejected",
      cancelled: "cancelled",
    },
    unknownState: "State",
    where: "Where",
    overlaps: (rooms: string) => `Overlaps ${rooms}`,
    outsideRooms: "Outside any mapped room",
    exactVolume: "Exact volume",
    whenLabel: "When",
    windowText: (start: string, end: string) => `${start} to ${end}`,
    windowFrom: (start: string) => `From ${start}, no end set`,
    waitingOn: "Waiting on",
    waitingYou: (roles: string) => (roles === "" ? "You" : `You, as ${roles}`),
    waitingNothing: "Nothing for you to do on this permit",
    rightNow: "Right now in this room",
    loadingPermit: "Loading the permit…",
    details: "Details",
    controls: "Controls",
    noControls: "No controls recorded.",
    confirmedBy: "Confirmed by",
    notConfirmed: "Not confirmed",
    validUntil: (when: string) => `valid until ${when}`,
    lastDecision: "Last decision",
    noDecision: "The safety engine has not decided on this permit yet.",
    overrideTitle: "Emergency override",
    overrideBy: "By",
    overrideCategory: "Category",
    overrideReason: "Reason",
    overrideExpires: "Expires",
    overrideFrom: (state: string) => `When it ends, the permit returns to ${stateLabel(state)}.`,
    handoverTitle: "Pending handover",
    handoverText: "Offered to",
    handoverBy: "by",
    handoverAt: "at",
    actions: "Actions",
    outOfDate:
      "This permit may be out of date: the last refresh failed. Actions are off until it loads again.",
    actionsOff: "Actions are off until the permit loads again.",
    actionsHint: "The server decides each action when it is signed; the recorded outcome is shown.",
    confirmControl: (kind: string) => `Confirm ${kind}`,
    suspendReason: "Reason for suspending",
    reasonRequired: "Give a reason.",
    handoverTo: "Hand over to",
    chooseMember: "Choose a member",
    memberRequired: "Choose who to hand the permit to.",
    noOtherMembers: "There is no other member to hand this permit to.",
    continueToSign: "Continue to sign",
    cancel: "Cancel",
    lastOutcome: "Last action",
    history: "History",
    historyLoading: "Loading the history…",
    historyEmpty: "No events yet.",
    historyEmptyRecent: "No events for this permit in the recent part of the site log.",
    historyRecentNote: "Showing the recent part of the site log.",
    showOlder: "Show older events",
    loadingOlder: "Loading older events…",
    historyBy: "by",
    historyNote: "From the site log. For reading only: the permit above is the server's current view.",
  },

  history: {
    created: "Created",
    transition: (name: string) => actionLabel(name).replace(/^./, (c) => c.toUpperCase()),
    handoverTo: "to",
    reason: "Reason:",
    control: (kind: string) => `Confirmed control ${kind}`,
    overridden: (category: string, minutes: number) =>
      `Emergency override (${category}, ${minutes} min)`,
    ticked: "Changed by the site clock",
    recheck: (kind: string) => `Re-checked by the safety engine after: ${kind.replace(/_/g, " ")}`,
  },

  create: {
    title: "New permit",
    intro: "Creating a permit is recorded in the site log. It is not signed.",
    permitType: "Permit type",
    noPermitTypes: "The site's rule packs define no permit types.",
    permitId: "Permit id",
    permitIdHint: "Suggested from the permit type. You can change it.",
    holder: "Holder",
    self: "(you)",
    you: "You",
    sectionWork: "The work",
    sectionWhen: "When",
    start: "Start",
    end: "End",
    maxDuration: (hours: number) => `At most ${hours} hours after the start.`,
    tooLong: (hours: number) => `The window may be at most ${hours} hours long for this permit type.`,
    endBeforeStart: "The end must be after the start.",
    missingTime: "Enter a start and an end.",
    missingId: "Enter a permit id.",
    missingHolder: "Choose a holder.",
    missingVolume: "Choose a space or enter a box.",
    submit: "Create permit",
    submitting: "Creating…",
    openPermit: (id: string) => `Open ${id}`,
  },

  volume: {
    legend: "Volume",
    fromSpace: "A space",
    numericBox: "Numeric box",
    space: "Space",
    chooseSpace: "Choose a space",
    loading: "Loading spaces…",
    min: (axis: string) => `Min ${axis}`,
    max: (axis: string) => `Max ${axis}`,
    boxHint: "Metres, z up. Each max must be greater than its min.",
    boxInvalid: "Enter a number in every box field, each max greater than its min.",
    describeBox: (min: string, max: string) => `Box from ${min} to ${max}`,
    describeOther: (type: string) => `A ${type} shape`,
  },

  override: {
    button: "Emergency override",
    title: "Emergency override",
    intro:
      "Use only in an emergency. The override lets this permit's work go ahead despite the safety check, for a limited time. It is signed and reported to site admins and area authorities.",
    noRules: "The site's rule packs define no override rules, so this permit can't be overridden.",
    reason: "Reason",
    reasonHint: (max: number) => `What is the emergency? No personal data. At most ${max} characters.`,
    reasonCount: (used: number, max: number) => `${used} of ${max} characters`,
    reasonRequired: "Give a reason.",
    reasonTooLong: (max: number) => `The reason may be at most ${max} characters.`,
    category: "Category",
    chooseCategory: "Choose a category",
    categoryRequired: "Choose a category.",
    duration: "Duration (minutes)",
    durationHint: (max: number) => `From 1 to ${max} minutes. It ends on its own after that.`,
    durationInvalid: (max: number) => `Enter a whole number of minutes from 1 to ${max}.`,
    continueToSign: "Continue to sign",
    cancel: "Cancel",
    lastOutcome: "Last override",
    endsIn: (left: string) => `Ends in ${left}`,
    hoursMinutes: (h: number, m: number) => `${h} h ${String(m).padStart(2, "0")} min`,
    minutesSeconds: (m: number, s: number) => `${m} min ${String(s).padStart(2, "0")} s`,
    timeUp: "Time is up. The override ends at the site's next clock check.",
    outOfDate:
      "This permit may be out of date: the last refresh failed. The override stays available; the server decides and records the outcome.",
    fixErrors: "Fix the fields marked below.",
    notCurrent: "Live updates are not connected: the override may already have ended.",
  },

  overrides: {
    title: "Overrides",
    intro: "Every emergency override on this site, newest first, as the server records them.",
    loading: "Loading overrides…",
    forbidden: "Not available for your role.",
    none: "No overrides recorded.",
    tableLabel: "Emergency overrides",
    colPermit: "Permit",
    colBy: "By",
    colReason: "Reason",
    colCategory: "Category",
    colSignedAt: "Signed at",
    colExpires: "Expires",
    colActive: "Status",
    active: "In effect",
    ended: "Ended",
  },

  areas: {
    title: "Closed areas",
    notAllowed: "Your roles do not let you close or reopen areas.",
    intro:
      "Closing an area makes every space in it not allowed for work while it is closed. Recorded in the site log; not signed.",
    loading: "Loading closed areas…",
    none: "No areas are closed.",
    window: (start: string, end: string) => `Closed ${start} to ${end}`,
    windowOpen: (start: string) => `Closed from ${start}, until reopened`,
    reopen: (label: string) => `Reopen ${label}`,
    reopenShort: "Reopen",
    reopenConfirm: (label: string) => `Reopen ${label}? Its spaces become available for work again.`,
    keepClosed: "Keep closed",
    closeTitle: "Close an area",
    areaId: "Area id",
    areaIdHint: "A short id for the site log, for example EVAC-1.",
    label: "Label",
    labelHint: "What people see, for example \"Plant room evacuated\".",
    start: "From",
    startHint: "Now unless you change it.",
    end: "Until (optional)",
    endHint: "Leave empty to keep it closed until it is reopened.",
    missingId: "Enter an area id.",
    missingLabel: "Enter a label.",
    missingVolume: "Choose a space or enter a box.",
    missingStart: "Enter when the closure starts.",
    endBeforeStart: "The end must be after the start.",
    submit: "Close area",
    submitting: "Closing…",
    lastOutcome: "Last area action",
  },

  check: {
    title: "Check here",
    intro: "Before you start work: pick the space, pick the work. The server answers and records the check.",
    loading: "Loading the site…",
    search: "Find a space",
    pickSpace: "Where are you?",
    noMatch: "No space matches.",
    noSpaces: "The site model has no spaces.",
    pickWork: "What work?",
    noWorkTypes: "The site's rule packs define no work types.",
    space: "Space",
    changeSpace: "Change space",
    checking: "Checking with the server…",
    forWork: (work: string) => `For: ${work}`,
    recorded: "This check is recorded in the site log.",
    changed: "Things have changed since this check. Check again.",
    catchingUp: "Getting the updates missed while disconnected. Wait, or check again.",
    unexpected: "The server's answer could not be read. Check again.",
    again: "Check again",
    otherWork: "Different work or place",
  },

  phone: {
    checking: "You're checking",
    word: {
      green: "Yes.",
      conditional: "Yes, with controls.",
      red: "No.",
      unknown: "Not current",
    },
    allowed: (work: string) => `${work} is allowed here right now.`,
    allowedWithControls: (work: string) => `${work} is allowed here right now, with controls.`,
    notAllowed: (work: string) => `${work} is not allowed here right now.`,
    notCurrent: "Not current. Check again.",
    why: "Why",
    source: "Source",
    noReasons: "The server gave no reasons.",
    permits: "Permits involved",
    controls: "Needed controls",
  },

  overview: {
    title: "Overview",
    subtitle: "What is open on this site and what waits on you, as the server holds it now.",
    openMap: "Open the map",
    stats: "Site in numbers",
    openPermits: "Open permits",
    openPermitsHint: (total: number) => (total === 1 ? "of 1 permit on this site" : `of ${total} permits on this site`),
    waitingOnYou: "Waiting on you",
    waitingHint: "permits with a step you can take",
    activeOverrides: "Active overrides",
    overridesHint: "emergency overrides in effect",
    closedAreas: "Closed areas",
    areasHint: "closed right now",
    loadingValue: "Loading",
    notLoaded: "Not loaded",
    waitingNone: "Nothing waits on you.",
    overridesNone: "No emergency override is in effect.",
    viewAll: "All permits",
    loadingHeadline: "Loading…",
    headlineFailed: "Permits could not be loaded.",
    /** The headline while the permits shown are not current: no count. */
    headlineNotCurrent: "Permits may not be current.",
    nothingWaits: "Nothing is waiting on you.",
    /** "One permit is waiting on you.", "12 permits are waiting on you." (controls to confirm count too). */
    permitsWaiting: (count: string, n: number) =>
      n === 1 ? `${count} permit is waiting on you.` : `${count} permits are waiting on you.`,
    mapNotCurrent: "The map is not current.",
    /** "Right now, hot work is allowed in 1 of 5 spaces." */
    mapAllowed: (work: string, k: number, n: number) =>
      `Right now, ${work} is allowed in ${k} of ${n} ${n === 1 ? "space" : "spaces"}.`,
    reviewPermits: "Review permits",
    miniMap: "Site map right now. Open the map",
    /** The mini-map's caption: "Hot work · right now". */
    miniMapCaption: (work: string) => `${work} · right now`,
    miniMapLive: "Live",
    review: "Review",
    reviewPermit: (id: string) => `Review ${id}`,
    requestedBy: (name: string) => `Requested by ${name}`,
    today: "Today on site",
  },

  /** The Overview's "Today on site": one sentence per site-log event. */
  activity: {
    loading: "Loading the site log…",
    /** Only the latest events are read, so "nothing" is never claimed. */
    none: "No recent changes.",
    /** An event this client has no words for. */
    other: "Something changed on this site.",
    siteCreated: "The site was set up.",
    engineUpgraded: "The safety engine was updated and every active permit was re-checked.",
    /** "Ana Reyes approved P-1". */
    did: (who: string, verb: string, what: string) => `${who} ${verb} ${what}`,
    /** "Ana Reyes tried to approve P-1 — refused". */
    tried: (who: string, verb: string, what: string) => `${who} tried to ${verb} ${what} — refused`,
    /** What someone did to a permit: [done, tried to …]. */
    permitVerbs: {
      create: ["created", "create"],
      request: ["requested", "request"],
      approve: ["approved", "approve"],
      reject: ["rejected", "reject"],
      issue: ["issued", "issue"],
      suspend: ["suspended", "suspend"],
      resume: ["resumed", "resume"],
      complete: ["completed the work on", "complete the work on"],
      close: ["closed", "close"],
      cancel: ["cancelled", "cancel"],
      handover: ["handed over", "hand over"],
      accept_handover: ["accepted the handover of", "accept the handover of"],
      withdraw_handover: ["withdrew the handover of", "withdraw the handover of"],
      override: ["overrode", "override"],
    } as Record<string, readonly [string, string]>,
    /** A transition this client does not know. */
    changedPermit: ["changed", "change"] as const,
    confirmed: (control: string) => [`confirmed the ${control} on`, `confirm the ${control} on`] as const,
    closedArea: ["closed area", "close area"] as const,
    reopenedArea: ["reopened area", "reopen area"] as const,
    activatedPacks: ["activated", "activate"] as const,
    rulePacks: "rule packs",
    roleGranted: (who: string, role: string, to: string) => `${who} gave ${to} the ${role} role`,
    roleRevoked: (who: string, role: string, from: string) => `${who} took the ${role} role from ${from}`,
    /** A refused role change, like other refused actions: "… — refused". */
    roleGrantRefused: (who: string, role: string, to: string) => `${who} tried to give ${to} the ${role} role — refused`,
    roleRevokeRefused: (who: string, role: string, from: string) =>
      `${who} tried to remove the ${role} role from ${from} — refused`,
    /** The site clock changed some permits: "The site clock updated GAS-1". */
    clockUpdated: (ids: string) => `The site clock updated ${ids}`,
    /** "someone" mid-sentence. */
    someoneLower: "someone",
  },

  me: {
    title: "Me",
    name: "Name",
    site: "Site",
    roles: "Your roles",
    noRoles: "No roles on this site.",
    overrides: "Overrides",
    areas: "Areas",
  },

  reasons: {
    underWay: (work: string, id: string) => `${work} ${id} is under way here.`.replace("  ", " "),
    underWayId: (id: string) => `${id} is under way here.`,
    hazards: (tags: string) => `Hazards: ${tags}.`,
    hazardOnly: (tags: string) => `Hazards here: ${tags}.`,
    forbidden: (a: string, b: string) => `${a} is never allowed near ${b}.`,
    conditional: (a: string, b: string) => `${a} near ${b} needs controls.`,
    thisWork: "This work",
    otherWork: "other work",
    areaClosed: (label: string) => `This area is closed: ${label}.`,
    controlMissing: (k: string) => `Needs ${k} confirmed.`,
    controlExpired: (k: string) => `${k} has expired. Confirm it again.`,
    systemLockedOut: (system: string, certificates: string) =>
      `${system} is locked out${certificates === "" ? "" : ` (${certificates})`}.`,
    constraint: (c: string) => `A site rule (${c}) is not met.`,
    cannotCheck: (message: string) => `Permo couldn't check this: ${message}`,
  },
} as const;
