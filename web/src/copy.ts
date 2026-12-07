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
  define_system: "define system",
  retire_system: "retire system",
  plan_isolation: "plan isolation",
  lock_point: "lock isolation point",
  verify_isolation: "verify isolation",
  join_isolation: "join isolation",
  leave_isolation: "leave isolation",
  remove_isolation: "remove isolation",
  report_isolation_lost: "report lost isolation",
  record_gas_test: "record gas test",
  report_gas: "report gas",
  record_training: "record training",
  withdraw_training: "withdraw training",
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

/** Isolation certificate states (`CertificateView.state`) as a label. */
const CERTIFICATE_STATES: Record<string, string> = {
  draft: "Draft",
  applied: "Applied",
  verified: "Verified",
  removed: "Removed",
  lost: "Reported lost",
};

/** "verified" → "Verified"; an unknown state, spaced out. */
export function certificateStateName(state: string): string {
  return CERTIFICATE_STATES[state] ?? state.replace(/[-_]+/g, " ");
}

export const copy = {
  appName: "Permo",

  errors: {
    network:
      "Can't reach the Permo server. Check your connection and try again.",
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

  // The demo build (sample data, read-only).
  demo: {
    banner: "Demo with sample data — nothing you do is saved",
    notCertified: "Permo is not certified safety software",
    bannerLink: "Source code",
    readOnly: "This is a demo — nothing is saved",
    /**
     * In place of copy.answer.answeredBy: the answer was recorded, not computed
     * now; `when` is the recording time shifted to today ("Today 22:33").
     */
    answeredAt: (when: string) => `Sample answer from the recorded data · ${when}`,
    notRecorded:
      "This is not in the demo data. The demo shows only what was recorded from the sample site.",
    live: "Demo data",
    liveHint: "Sample data recorded from the demo site. Nothing updates live.",
    peopleTitle: "Sample people",
    peopleIntro: "Sign in as one of them. Every password is demo.",
    signInAs: (name: string) => `Use ${name}`,
    peopleUnavailable: "The demo data could not be loaded. Reload the page to try again.",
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
    isolations: "Isolations",
    gas: "Gas tests",
    people: "People",
    help: "Help",
    me: "Me",
    tabs: "Main sections",
    account: "Account",
    signedInAs: (name: string) => `Signed in as ${name}`,
    signOut: "Sign out",
    loadingSite: "Loading site…",
    siteRefreshFailed: (why: string) =>
      `Could not refresh this site's details. ${why}`,
  },

  live: {
    live: "Live",
    liveHint: "Live updates are connected.",
    connecting: "Connecting…",
    updating: "Updating…",
    notLive: "Not live",
    unavailable: "Site unavailable",
    notLiveHint:
      "Live updates are not connected. What you see may not be current.",
    bannerConnecting:
      "Connecting to live updates. What you see may not be current.",
    bannerUpdating: "Getting the latest data. What you see may not be current.",
    bannerStale:
      "Not live: no updates for a while. What you see may not be current. Reconnecting…",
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
    view3dUnavailable:
      "The 3D view can't run on this device. Use the list of spaces.",
    view3dHint:
      "Drag to turn, scroll or pinch to zoom, tap a space to select it.",
    showPermits: "Permit volumes",
    showAreas: "Closed areas",
    resetView: "Reset view",
    legendPermit: "Work under a permit (white block)",
    legendArea: "Closed area (dashed outline)",
    showIsolations: "Show isolations",
    lockedOut: "Locked out",
    legendLockout: "Locked out (padlock, grey hatch)",
    showUnsafeAir: "Show unsafe air",
    unsafeAir: "Unsafe air",
    legendUnsafeAir: "Unsafe air (gas symbol, wavy lines)",
    patternConditional: "striped",
    patternRed: "cross-hatched",
    patternUnknown: "dotted",
  },

  plan: {
    sheetLabel: (level: string) => `${level} plan`,
    roomLabel: (
      room: string,
      verdict: string,
      lockedOut = false,
      unsafeAir = false,
    ) =>
      `${room}, ${verdict}${lockedOut ? ", locked out" : ""}${unsafeAir ? ", unsafe air" : ""}`,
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
    passwordIntro:
      "Enter your password to sign. Your signature is recorded in the site log.",
    submit: "Sign",
    checking: "Checking your password…",
    sending: "Recording your signed action…",
    wrongPassword: "Wrong password. Try again.",
    tooManyAttempts: (retryAfter?: number) =>
      retryAfter === undefined
        ? "Too many failed attempts. Wait a while, then try again."
        : `Too many failed attempts. Wait ${duration(retryAfter)}, then try again.`,
    reauthenticate:
      "Your password confirmation expired. Enter your password again to sign.",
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
    doneState: (state: string) =>
      `Done. The permit is now ${stateLabel(state)}.`,
    recorded: "This refusal is recorded in the site log.",
    unknownTitle: "The server refused this.",
    unknownCode: (code: string) => `Reason code: ${code}`,
    neededRoles: (roles: readonly string[]) =>
      `Needed role: ${roles.map(roleLabel).join(" or ")}.`,
    noRole: "No role may take this step.",
    askAdmin: "Ask a site admin which role this needs.",
    fromState: (state: string) =>
      `When you signed, the permit was ${stateLabel(state)}.`,
    step: (transition: string) => `Requested step: ${actionLabel(transition)}.`,
    requiredControls: (kinds: readonly string[]) =>
      `Required controls: ${kinds.join(", ")}.`,
    errors: {
      UnknownPermit: "This permit does not exist on this site.",
      UnknownPermitType:
        "The site's rule packs do not define this permit type.",
      Forbidden: "Your roles do not allow this.",
      InvalidTransition:
        "This step is not allowed in the permit's current state.",
      Blocked: "Not allowed: the safety check blocks this.",
      ControlsNotConfirmed:
        "Not allowed yet: the required controls are not all confirmed.",
      WindowTooLong: "The time window is longer than this permit type allows.",
      InvalidWindow: "The time window is not valid.",
      InvalidOverride: "This override is outside the site's override rules.",
      Site: "The site model does not allow this.",
      Registry: "The site's rule packs do not allow this.",
      Engine: "The safety engine could not evaluate this.",
      Geometry: "The volume is not valid.",
      UnknownArea: "This closed area does not exist.",
      LastAdmin: "The site must keep at least one site admin.",
      InvalidPack:
        "The rule packs could not be activated: they do not work together.",
      SignatureRequired:
        "The site's rule packs define no statement for this action, so it can't be signed.",
      StatementMismatch: "The statement changed. Please read it again.",
      ReauthenticationStale:
        "Your password confirmation was too old when the action was recorded. Try again.",
      IsolationNotVerified:
        "Not allowed yet: a system the work needs isolated is not under a verified isolation this permit has joined.",
      JoinedToLostIsolation:
        "Not allowed: this permit is joined to an isolation reported lost.",
      IsolationRequired:
        "This permit type needs at least one system isolated before it can be requested.",
      SystemLockedOut:
        "Not allowed: a system this work needs live is locked out, and an emergency override never covers that.",
      IsolationStatementsMissing:
        "These rule packs can't be activated while isolations are in use: they must keep every isolation statement.",
      UnknownSystem: "This system does not exist on this site.",
      SystemRetired: "This system is retired.",
      SystemHeld:
        "This system is locked out under an isolation, so it can't be changed or retired.",
      UnknownCertificate: "This isolation does not exist on this site.",
      CertificateState:
        "This step is not allowed in the isolation's current state.",
      PermitsJoined: "Permits are still joined to this isolation.",
      NotCovered:
        "This isolation does not cover a system the permit needs isolated.",
      LeaveNotAllowed:
        "The permit can't leave this isolation while its work is under way.",
      JoinNotAllowed: "This permit has ended, so it can't join an isolation.",
      NotHolder: "Only the permit holder can do this.",
      NotJoined: "The permit is not joined to this isolation.",
      NoSiteRole: "You hold no role on this site.",
      UnknownPoint: "This isolation point does not exist.",
      UnknownSpace: "A space named here does not exist in the site model.",
      InvalidSystem:
        "The system is not valid: it needs at least one point and one space it serves.",
      InvalidId: "An id is not valid.",
      DuplicateSystem: "A system is named more than once.",
      DuplicateCertificate: "An isolation with this id already exists.",
      NoSystems: "Choose at least one system.",
      UnknownGas: "A gas named here is not defined by the site's rule packs.",
      BadReading: "A reading is not a valid number.",
      NoGases: "The site's rule packs define no gases.",
      NoGasNamed: "Name at least one gas.",
      EvidenceLinked:
        "This control is confirmed by a passing gas test, not by a signature.",
      GasEvidenceMissing:
        "Not allowed: a space of the work has no passing gas test.",
      AtmosphereUnsafe:
        "Not allowed: the air in a space of the work is unsafe.",
      GasPacksConflict:
        "These rule packs can't be activated together: more than one defines gases.",
      GasStatementsRequired:
        "These rule packs can't be activated: they define gases but no gas test statements.",
      TrainingNotCurrent:
        "Not allowed: your training for this role is not current.",
      HolderTrainingNotCurrent:
        "Not allowed: the permit holder's training is not current.",
      SelfRecording: "Nobody can record or withdraw their own training.",
      UnknownCourse: "The site's rule packs do not define this course.",
      BadTrainingDates:
        "The training dates are not valid: the pass day can't be in the future, and the expiry must come after it and not later than the course allows.",
      UnknownTrainingRecord:
        "This training record does not exist on this site.",
      AlreadyWithdrawn: "This training was already withdrawn.",
    } as Record<string, string>,
    hints: {
      InvalidOverride:
        "An override needs the override authority role, a reason, a category from the site's list and a duration within the site's limit.",
      ReauthenticationStale: "Sign promptly after entering your password.",
      SignatureRequired: "Ask a site admin to check the packs.",
      IsolationNotVerified:
        "Join a verified isolation for each system the work needs isolated, then try again.",
      JoinedToLostIsolation:
        "Leave the lost isolation and join a fresh verified one, then try again.",
      SystemLockedOut:
        "The isolation must be removed before live work on the system can go ahead.",
      IsolationStatementsMissing:
        "Remove every isolation first, or choose packs that keep the isolation statements.",
      PermitsJoined: "Every permit must leave it first.",
      GasEvidenceMissing:
        "Record a passing gas test of every space of the work, then try again.",
      AtmosphereUnsafe:
        "An emergency override never covers unsafe air. A passing gas test clears the space.",
      TrainingNotCurrent: "A competency assessor can record renewed training.",
      HolderTrainingNotCurrent:
        "A competency assessor can record the holder's renewed training, or the permit can be handed to someone trained.",
      SelfRecording: "Ask another competency assessor or a site admin.",
    } as Record<string, string>,
    /** A training refusal, per course (a course's name, lower-cased mid-sentence). */
    training: {
      yourExpired: (course: string, date: string) =>
        `Your ${course} training expired on ${date}`,
      yourWithdrawn: (course: string, date: string) =>
        `Your ${course} training was withdrawn on ${date}`,
      yourMissing: (course: string) =>
        `You have no ${course} training on record`,
      /** The people list could not be read (or is loading): the course names alone. */
      yourNotCurrent: (course: string) =>
        `Your ${course} training is not current`,
      holderNotCurrent: (course: string) =>
        `The permit holder has no current ${course} training`,
      forRole: (role: string) => `Needed for the ${roleLabel(role)} role.`,
    },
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
    pickPermitHint:
      "Choose a permit from the list to see its progress, details and actions.",
    newPermit: "New permit",
    hideNew: "Hide the form",
    back: "All permits",
    heldBy: (name: string) => `Held by ${name}`,
    progress: "Progress",
    steps: {
      requested: "Requested",
      approved: "Approved",
      active: "Active",
      closed: "Closed",
    },
    stepState: {
      done: "done",
      current: "now",
      todo: "not yet",
      skipped: "skipped",
    },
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
    overrideFrom: (state: string) =>
      `When it ends, the permit returns to ${stateLabel(state)}.`,
    handoverTitle: "Pending handover",
    handoverText: "Offered to",
    handoverBy: "by",
    handoverAt: "at",
    actions: "Actions",
    outOfDate:
      "This permit may be out of date: the last refresh failed. Actions are off until it loads again.",
    actionsOff: "Actions are off until the permit loads again.",
    actionsHint:
      "The server decides each action when it is signed; the recorded outcome is shown.",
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
    isolation: "Isolation",
    isolationLoading: "Loading isolations…",
    needIsolated: "Needs it isolated",
    needLive: "Needs it live",
    isolationMissing: "Isolation missing",
    isolatedUnder: (ids: string) => `Isolated under ${ids}`,
    notJoined: (id: string) => `${id} is verified. Join it to work under it.`,
    noVerified: "No verified isolation covers it yet.",
    joinedLost: (ids: string) =>
      `Joined to ${ids}, reported lost. Leave it and join a fresh isolation.`,
    joinedNotVerified: (ids: string) => `Joined to ${ids}, not verified.`,
    liveOk: "Not locked out",
    lockedOutUnder: (ids: string) => `Locked out under ${ids}`,
    lockedOut: "Locked out",
    joinIsolation: (id: string) => `Join isolation ${id}`,
    leaveIsolation: (id: string) => `Leave isolation ${id}`,
    /** Shown under Issue or Resume while the isolation gate would refuse it. */
    gateRefuses: (step: string, systems: string) =>
      `${step} is refused until every system the work needs isolated is under a verified isolation this permit has joined. Missing: ${systems}.`,
    /** A space of the work covered by a passing gas test. */
    evidenceCovered: (space: string, until: string, test: string) =>
      `${space}: clear until ${until} (${test})`,
    /** The spaces of the work no passing gas test covers. */
    evidenceMissing: (spaces: string) => `No passing gas test: ${spaces}`,
    /** Part of the work is outside the mapped rooms: no gas test can cover it. */
    evidenceOutside:
      "Part of the work is outside the mapped rooms: no gas test can cover it.",
    /** Shown under Issue or Resume while part of the work is outside the mapped rooms. */
    gasGateOutside: (step: string) =>
      `${step} is refused: part of the work is outside the mapped rooms, where no gas test can cover it. Cancel this permit and create it again, drawn inside the rooms.`,
    /** Shown under Issue or Resume while a space of the work has no passing gas test. */
    gasGateRefuses: (step: string, spaces: string) =>
      `${step} is refused until a passing gas test covers every space of the work. Not covered: ${spaces}.`,
    /** Where a step's button would be, when the server refuses it for training (`blocked`). */
    stepBlocked: (step: string, reason: string) =>
      `${step} is refused: ${reason}.`,
    /** Where the override button would be, when the server refuses it (`override_blocked`). */
    overrideBlocked: (reason: string) =>
      `Emergency override is refused: ${reason}.`,
    history: "History",
    historyLoading: "Loading the history…",
    historyEmpty: "No events yet.",
    historyEmptyRecent:
      "No events for this permit in the recent part of the site log.",
    historyRecentNote: "Showing the recent part of the site log.",
    showOlder: "Show older events",
    loadingOlder: "Loading older events…",
    historyBy: "by",
    historyNote:
      "From the site log. For reading only: the permit above is the server's current view.",
  },

  history: {
    created: "Created",
    transition: (name: string) =>
      actionLabel(name).replace(/^./, (c) => c.toUpperCase()),
    handoverTo: "to",
    reason: "Reason:",
    control: (kind: string) => `Confirmed control ${kind}`,
    overridden: (category: string, minutes: number) =>
      `Emergency override (${category}, ${minutes} min)`,
    ticked: "Changed by the site clock",
    recheck: (kind: string) =>
      `Re-checked by the safety engine after: ${kind.replace(/_/g, " ")}`,
    joined: (id: string) => `Joined isolation ${id}`,
    left: (id: string) => `Left isolation ${id}`,
    leftOnClose: (ids: string) => `left isolation ${ids}`,
    lost: (id: string) => `Isolation ${id} reported lost`,
    /** "Gas test GT-2 of Level 2 plant room: fail". */
    gasTest: (id: string | null, space: string, result: string | null) =>
      `Gas test${id === null ? "" : ` ${id}`} of ${space}${result === null ? "" : `: ${result}`}`,
    gasResult: {
      pass: "pass",
      fail: "fail",
      incomplete: "incomplete",
    } as Record<string, string>,
    /** "Gas reported in Level 2 (GR-1)". */
    gasReported: (id: string | null, space: string) =>
      `Gas reported in ${space}${id === null ? "" : ` (${id})`}`,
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
    tooLong: (hours: number) =>
      `The window may be at most ${hours} hours long for this permit type.`,
    endBeforeStart: "The end must be after the start.",
    missingTime: "Enter a start and an end.",
    missingId: "Enter a permit id.",
    missingHolder: "Choose a holder.",
    missingVolume: "Choose a space or enter a box.",
    sectionSystems: "Systems",
    systemsIntro:
      "Name each system the work needs isolated (dead) or live. Systems serving the chosen space come first.",
    systemsLoading: "Loading systems…",
    noSystems: "No systems are defined on this site.",
    needNone: "Not involved",
    needIsolated: "Isolated (made dead for the work)",
    needLive: "Live (on during the work)",
    servesHere: "Serves the chosen space",
    isolationRequired:
      "This permit type needs at least one system isolated: the site's rule packs require it.",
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
    boxInvalid:
      "Enter a number in every box field, each max greater than its min.",
    describeBox: (min: string, max: string) => `Box from ${min} to ${max}`,
    describeOther: (type: string) => `A ${type} shape`,
  },

  override: {
    button: "Emergency override",
    title: "Emergency override",
    intro:
      "Use only in an emergency. The override lets this permit's work go ahead despite the safety check, for a limited time. It is signed and reported to site admins and area authorities.",
    noRules:
      "The site's rule packs define no override rules, so this permit can't be overridden.",
    reason: "Reason",
    reasonHint: (max: number) =>
      `What is the emergency? No personal data. At most ${max} characters.`,
    reasonCount: (used: number, max: number) => `${used} of ${max} characters`,
    reasonRequired: "Give a reason.",
    reasonTooLong: (max: number) =>
      `The reason may be at most ${max} characters.`,
    category: "Category",
    chooseCategory: "Choose a category",
    categoryRequired: "Choose a category.",
    duration: "Duration (minutes)",
    durationHint: (max: number) =>
      `From 1 to ${max} minutes. It ends on its own after that.`,
    durationInvalid: (max: number) =>
      `Enter a whole number of minutes from 1 to ${max}.`,
    continueToSign: "Continue to sign",
    cancel: "Cancel",
    lastOutcome: "Last override",
    endsIn: (left: string) => `Ends in ${left}`,
    hoursMinutes: (h: number, m: number) =>
      `${h} h ${String(m).padStart(2, "0")} min`,
    minutesSeconds: (m: number, s: number) =>
      `${m} min ${String(s).padStart(2, "0")} s`,
    timeUp: "Time is up. The override ends at the site's next clock check.",
    outOfDate:
      "This permit may be out of date: the last refresh failed. The override stays available; the server decides and records the outcome.",
    fixErrors: "Fix the fields marked below.",
    notCurrent:
      "Live updates are not connected: the override may already have ended.",
  },

  overrides: {
    title: "Overrides",
    intro:
      "Every emergency override on this site, newest first, as the server records them.",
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
    reopenConfirm: (label: string) =>
      `Reopen ${label}? Its spaces become available for work again.`,
    keepClosed: "Keep closed",
    closeTitle: "Close an area",
    areaId: "Area id",
    areaIdHint: "A short id for the site log, for example EVAC-1.",
    label: "Label",
    labelHint: 'What people see, for example "Plant room evacuated".',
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

  isolations: {
    title: "Isolations",
    intro:
      "Systems that can be locked out, and the isolations that lock them. Every step is signed.",
    loading: "Loading isolations…",
    systems: "Systems",
    noSystems: "No systems are defined yet.",
    certificates: "Isolations",
    noCertificates: "No isolations yet.",
    showRemoved: "Show removed",
    kind: "Kind",
    serves: "Serves",
    points: "Isolation points",
    retired: "Retired",
    notHeld: "Not locked out",
    heldBy: (ids: string) => `Locked out under ${ids}`,
    /** A holder reported lost, in a list of holders: "C1 (reported lost)". */
    holderLost: (id: string) =>
      `${id} (${certificateStateName("lost").toLowerCase()})`,
    loadFailed: "Isolations could not be loaded.",
    retire: (name: string) => `Retire ${name}`,
    defineTitle: "Define a system",
    defineIntro:
      "A system and the points that isolate it. Signed by an isolation authority.",
    systemId: "System id",
    systemIdHint: "A short id for the site log, for example lv-board-2.",
    systemName: "Name",
    systemKind: "Kind",
    systemKindHint: "For example electrical, mechanical or process.",
    servesLegend: "Spaces it serves",
    pointsLegend: "Isolation points",
    pointId: "Point id",
    pointName: "Point name",
    pointSpace: "Where",
    pointMethod: "How to isolate it",
    pointMethodHint: "For example: Open breaker 2.4, lock and tag.",
    addPoint: "Add a point",
    removePoint: (n: number) => `Remove point ${n}`,
    pointHeading: (n: number) => `Point ${n}`,
    chooseSpace: "Choose a space",
    missingSystemId: "Enter a system id.",
    missingSystemName: "Enter a name.",
    missingServes: "Choose at least one space it serves.",
    missingPoint: "Fill in every point: id, name, where and how.",
    defineSubmit: "Continue to sign",
    planTitle: "Plan an isolation",
    planIntro:
      "Choose the systems to lock out. Each point is then locked and signed for on its own.",
    certificateId: "Isolation id",
    certificateIdHint: "A short id for the site log, for example C-4.",
    planSystems: "Systems to lock out",
    missingCertificateId: "Enter an isolation id.",
    missingPlanSystems: "Choose at least one system.",
    planSubmit: "Continue to sign",
    certificate: (id: string) => `Certificate ${id}`,
    state: "State",
    covers: "Covers",
    lockedBy: "Locked by",
    notLocked: "Not locked",
    lock: (point: string) => `Lock ${point}`,
    verifiedBy: "Verified by",
    joined: "Permits joined",
    noneJoined: "No permit has joined it.",
    lostBy: "Reported lost by",
    lostReason: "Reason",
    verify: (id: string) => `Verify isolation ${id}`,
    remove: (id: string) => `Remove isolation ${id}`,
    removeHint:
      "Removing returns the systems to service. Every permit must leave first.",
    lastOutcome: "Last isolation action",
  },

  /** Gas tests and reports of gas: the air of each space. */
  gas: {
    title: "Gas tests",
    intro:
      "The air in each space: gas tests and reports of gas. Every test and report is signed.",
    loading: "Loading gas tests…",
    loadFailed: "Gas tests could not be loaded.",
    spaces: "Spaces",
    noSpaces: "The site model has no spaces to test.",
    unsafeAir: "Unsafe air",
    /** Unsafe, with the gases that made it so: "Unsafe air: Flammable gas". */
    unsafeGases: (gases: string) =>
      gases === "" ? "Unsafe air" : `Unsafe air: ${gases}`,
    unsafeSince: (when: string) => `Since ${when}`,
    unsafeHazards: (hazards: string) => `Unsafe for: ${hazards}.`,
    unsafeFrom: (ids: string) => `From ${ids}`,
    clearUntil: (when: string) => `Clear until ${when}`,
    expiredAt: (when: string) => `Test expired at ${when}`,
    neverTested: "Never tested",
    /** A clear or expired space whose end time the server did not give (never expected). */
    untilUnknown: "an unknown time",
    latestTest: (id: string) => `Latest test ${id}`,
    gases: "Gases and safe limits",
    noGases:
      "The site's rule packs define no gases, so gas tests can't be recorded.",
    /** A gas's safe range: "at least 19.5 and at most 23.5 % vol", "below 10 % LEL". */
    limitAtLeast: (v: string) => `at least ${v}`,
    limitAbove: (v: string) => `above ${v}`,
    limitAtMost: (v: string) => `at most ${v}`,
    limitBelow: (v: string) => `below ${v}`,
    limitJoin: " and ",
    tests: "Gas tests",
    noTests: "No gas tests yet.",
    testHeading: (id: string, space: string) => `${id} · ${space}`,
    testedBy: "Tested by",
    instrumentUsed: "Instrument",
    result: { pass: "Pass", fail: "Fail", incomplete: "Incomplete" } as Record<
      string,
      string
    >,
    failedGases: (gases: string) => `Out of limit: ${gases}`,
    missingGases: (gases: string) => `Not read: ${gases}`,
    reports: "Reports of gas",
    noReports: "No gas reported.",
    reportedBy: "Reported by",
    record: "Record gas test",
    recordIntro:
      "Test the air of one space. A pass clears it for a while; a fail makes it unsafe.",
    space: "Space",
    chooseSpace: "Choose a space",
    instrument: "Instrument",
    instrumentHint:
      "The detector used, for example its make and serial number.",
    readings: "Readings",
    readingsHint:
      "Leave a gas empty if it was not read: the test is then incomplete.",
    readingLabel: (gas: string, unit: string) => `${gas} (${unit})`,
    safeRange: (range: string) => `Safe: ${range}`,
    outOfLimit: (range: string) =>
      `Out of limit: the safe range is ${range}. The test will be recorded as a fail.`,
    badReading: (gas: string) =>
      `${gas}: enter a number such as 19.5, with at most three decimals.`,
    missingSpace: "Choose the space you tested.",
    missingInstrument: "Enter the instrument used.",
    noReadings: "Enter at least one reading.",
    continueToSign: "Continue to sign",
    cancel: "Cancel",
    lastOutcome: "Last gas action",
    report: "Report gas",
    reportIntro:
      "Smelled, seen or measured gas? Report it: the space is unsafe until a passing test.",
    reportSpace: "Where?",
    reportGases: "Which gas?",
    reportNote: "What did you notice?",
    reportNoteHint:
      "For example: a smell of gas by the boiler. No personal data.",
    missingGasesPicked: "Choose at least one gas.",
    missingReportSpace: "Choose where you found it.",
    here: "Air here",
    hereLoading: "Loading gas tests…",
    /** The space picker's groups when floors may be tested. */
    rooms: "Rooms",
    floors: "Floors (levels and the site)",
    /** A level's or the site's own marking (a floor-wide report). */
    floorMarking: "Floor marking",
    floorTestNote:
      "A test of a whole floor clears the floor marking only: each room on it still needs its own passing test, and it is never evidence for a permit.",
  },

  /** People: everyone's roles and training, recording and withdrawing it. */
  people: {
    title: "People",
    intro:
      "Everyone with a role on this site: their roles and their training. A role can't be used while a course it needs is not current.",
    loading: "Loading people…",
    loadFailed: "People could not be loaded.",
    none: "Nobody holds a role on this site yet.",
    training: "Training",
    noTraining: "No training on record.",
    roles: "Roles",
    noRoles: "No roles",
    you: "(you)",
    /** A role whose courses are not all current: "Missing for gas tester". */
    missingFor: (role: string) => `Missing for ${roleLabel(role)}`,
    roleNotUsable: (role: string) => `${roleLabel(role)} (can't be used)`,
    roleRechecking: (role: string) => `${roleLabel(role)} (being rechecked)`,
    /** A course ran out since the server answered: which roles it stops is being re-read. */
    rechecking:
      "A course ran out since this was read. Which roles it stops is being rechecked.",
    currentUntil: (date: string) => `Current until ${date}`,
    expiresIn: (days: number) =>
      days === 0
        ? "Expires today"
        : days === 1
          ? "Expires in 1 day"
          : `Expires in ${days} days`,
    expiredOn: (date: string) => `Expired on ${date}`,
    withdrawnOn: (date: string) => `Withdrawn on ${date}`,
    withdrawnReason: (reason: string) => `Why: ${reason}`,
    passedOn: (date: string) => `Passed ${date}`,
    certificate: (ref: string) => `Certificate ${ref}`,
    recordedBy: "Recorded by",
    withdrawnBy: "Withdrawn by",
    record: "Record training",
    recordIntro:
      "Record a course someone has passed. Nobody can record their own training.",
    person: "Person",
    choosePerson: "Choose a person",
    course: "Course",
    chooseCourse: "Choose a course",
    passed: "Date passed",
    expires: "Last day it counts",
    expiresHint: (date: string) =>
      `The course allows up to ${date}. An earlier day is allowed; a later one is refused.`,
    expiresHintNone:
      "This course has no set validity: enter the last day it counts.",
    certificateLabel: "Certificate reference",
    certificateHint:
      "The certificate's number or reference. Only the person, competency assessors and site admins see it.",
    missingPersonPicked: "Choose the person who passed the course.",
    missingCoursePicked: "Choose the course.",
    missingPassed: "Enter the date the course was passed.",
    passedInFuture: "The date passed can't be in the future.",
    missingExpires: "Enter the last day the training counts.",
    expiresBeforePassed: "The last day must come after the date passed.",
    expiresTooLate: (date: string) =>
      `The last day can't be later than ${date}.`,
    missingCertificate: "Enter the certificate reference.",
    certificateTooLong:
      "The certificate reference can be at most 200 characters.",
    noCourses:
      "The site's rule packs define no courses, so training can't be recorded.",
    noOneElse: "There is nobody else to record training for.",
    continueToSign: "Continue to sign",
    cancel: "Cancel",
    lastOutcome: "Last training action",
    withdraw: "Withdraw training",
    withdrawFor: (id: string, course: string, person: string) =>
      `Withdraw ${id}: ${course}, ${person}`,
    withdrawIntro:
      "Withdrawn training no longer counts. Work already signed stays valid.",
    reason: "Why is it withdrawn?",
    reasonHint:
      "For example: after an incident. Only the person, competency assessors and site admins see it.",
    missingReason: "Enter why the training is withdrawn.",
    reasonTooLong: "The reason can be at most 1000 characters.",
  },

  /** Reporting an isolation lost (any site role): a reason, then the signature. */
  reportLost: {
    button: (id: string) => `Report lost isolation ${id}`,
    buttonShort: "Report lost isolation",
    reason: "What did you find?",
    reasonHint: "For example: a lock missing, a valve open. No personal data.",
    reasonRequired: "Say what you found.",
    continueToSign: "Continue to sign",
    cancel: "Cancel",
    lastOutcome: "Report",
  },

  check: {
    title: "Check here",
    intro:
      "Before you start work: pick the space, pick the work. The server answers and records the check.",
    introDemo: "Before you start work: pick the space, pick the work. The answer comes from the sample data.",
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
    recordedDemo: "Answer from the sample data — not saved.",
    changed: "Things have changed since this check. Check again.",
    catchingUp:
      "Getting the updates missed while disconnected. Wait, or check again.",
    unexpected: "The server's answer could not be read. Check again.",
    again: "Check again",
    otherWork: "Different work or place",
    lockedOutHere: "Locked out here",
    lockedOutIntro:
      "These systems are locked out for work in this space. If an isolation can't be relied on, report it.",
    lockedOutUnder: (ids: string) => `Locked out under ${ids}`,
    lockedOutLostIntro:
      "An isolation here was reported lost. Do not rely on it: stop work on these systems until a fresh isolation is verified.",
    isolationsLoading: "Loading isolations…",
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
    allowedWithControls: (work: string) =>
      `${work} is allowed here right now, with controls.`,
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
    subtitle:
      "What is open on this site and what waits on you, as the server holds it now.",
    openMap: "Open the map",
    stats: "Site in numbers",
    openPermits: "Open permits",
    openPermitsHint: (total: number) =>
      total === 1
        ? "of 1 permit on this site"
        : `of ${total} permits on this site`,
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
      n === 1
        ? `${count} permit is waiting on you.`
        : `${count} permits are waiting on you.`,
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
    engineUpgraded:
      "The safety engine was updated and every active permit was re-checked.",
    /** "Ana Reyes approved P-1". */
    did: (who: string, verb: string, what: string) => `${who} ${verb} ${what}`,
    /** "Ana Reyes tried to approve P-1 — refused". */
    tried: (who: string, verb: string, what: string) =>
      `${who} tried to ${verb} ${what} — refused`,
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
      withdraw_handover: [
        "withdrew the handover of",
        "withdraw the handover of",
      ],
      override: ["overrode", "override"],
    } as Record<string, readonly [string, string]>,
    /** A transition this client does not know. */
    changedPermit: ["changed", "change"] as const,
    confirmed: (control: string) =>
      [`confirmed the ${control} on`, `confirm the ${control} on`] as const,
    closedArea: ["closed area", "close area"] as const,
    reopenedArea: ["reopened area", "reopen area"] as const,
    activatedPacks: ["activated", "activate"] as const,
    rulePacks: "rule packs",
    definedSystem: ["defined system", "define system"] as const,
    retiredSystem: ["retired system", "retire system"] as const,
    plannedIsolation: ["planned", "plan"] as const,
    lockedPoint: (point: string) =>
      [`locked point ${point} of`, `lock point ${point} of`] as const,
    verifiedIsolation: ["verified", "verify"] as const,
    joinedIsolation: (permit: string) =>
      [`joined ${permit} to`, `join ${permit} to`] as const,
    leftIsolation: (permit: string) =>
      [`took ${permit} off`, `take ${permit} off`] as const,
    removedIsolation: ["removed", "remove"] as const,
    reportedLost: ["reported lost", "report lost"] as const,
    /** An isolation certificate mid-sentence: "isolation C1". */
    isolation: (id: string) => `isolation ${id}`,
    roleGranted: (who: string, role: string, to: string) =>
      `${who} gave ${to} the ${role} role`,
    roleRevoked: (who: string, role: string, from: string) =>
      `${who} took the ${role} role from ${from}`,
    /** A refused role change, like other refused actions: "… — refused". */
    roleGrantRefused: (who: string, role: string, to: string) =>
      `${who} tried to give ${to} the ${role} role — refused`,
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
    isolations: "Isolations",
    gas: "Gas tests",
    people: "People",
    training: "Your training",
    trainingLoading: "Loading your training…",
    trainingFailed: "Your training could not be loaded.",
    noTraining: "No training on record.",
  },

  reasons: {
    underWay: (work: string, id: string) =>
      `${work} ${id} is under way here.`.replace("  ", " "),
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
    atmosphereUnsafe: (label: string) => `Unsafe air: ${label}`,
    constraint: (c: string) => `A site rule (${c}) is not met.`,
    cannotCheck: (message: string) => `Permo couldn't check this: ${message}`,
  },

  help: {
    /** The small link beside a refusal, a blocked step or a reason line. */
    why: "Why?",
    /** The help sheet's title. */
    sheetTitle: "Help",
    /** The lines the screen already shows, repeated at the top of the sheet. */
    facts: "What this screen says",
    openInHelp: "Open in Help",
    close: "Close",
    whoCanDoThis: "Who can do this:",
    /** The small link in each screen's header. */
    link: "Help",
    title: "Help",
    intro: "How Permo works, job by job, and answers to the questions people ask most.",
    searchLabel: "Search help",
    resultsLabel: "Search results",
    searchPlaceholder: "Search help, for example “cant issue”",
    yourJobs: "Your jobs",
    guideByJob: "Guide, by job",
    faqTitle: "Questions people ask",
    noResults: "Nothing in help matches that. Try other words, or ask a site admin.",
    results: (n: number) => (n === 1 ? "1 answer" : `${n} answers`),
    notFound: "That help page doesn't exist",
    backToHelp: "All of help",
    related: "Related",
  },
} as const;
