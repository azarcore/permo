// Hand-written types for the site event bodies (`data` of `GET /events` rows
// and stream frames), mirroring crates/permo-events/src/body.rs and dto.rs.
// The OpenAPI document describes them only as generic objects. Checked
// against real server output in the end-to-end contract test.

/** RFC 3339 timestamp. */
export type Timestamp = string;

export interface Vec3 {
  x: number;
  y: number;
  z: number;
}

/** `permo_spatial::Shape` (metres, z up). */
export type Shape =
  | { type: "box"; min: Vec3; max: Vec3 }
  | { type: "prism"; polygon: [number, number][]; z_min: number; z_max: number }
  | { type: "cylinder"; center: [number, number]; radius: number; z_min: number; z_max: number }
  | { type: "sphere"; center: Vec3; radius: number }
  | { type: "union"; parts: Shape[] };

export interface PackPin {
  id: string;
  version: string;
  content_hash: string;
}

export interface PinRef {
  id: string;
  version: string;
}

export interface TimeWindow {
  start: Timestamp;
  end: Timestamp | null;
}

export interface Signature {
  statement_id: string;
  statement_version: number;
  statement_hash: string;
  reauthenticated_at: Timestamp;
}

export interface Control {
  kind: string;
  params: Record<string, string>;
}

export interface Reason {
  code: string;
  source: string;
  message: string;
  related: string[];
}

export interface Decision {
  verdict: "green" | "conditional" | "red";
  controls: Control[];
  reasons: Reason[];
  evaluated_at: Timestamp;
  packs: PinRef[];
}

export interface Recheck {
  activity: string;
  decision: Decision;
}

export type Outcome =
  | { result: "ok" }
  | { result: "state"; state: string }
  | { result: "error"; error: string };

export type Transition =
  | { name: "request" }
  | { name: "approve" }
  | { name: "reject" }
  | { name: "issue" }
  | { name: "suspend"; reason: string }
  | { name: "resume" }
  | { name: "complete" }
  | { name: "close" }
  | { name: "cancel" }
  | { name: "handover"; to: string }
  | { name: "accept_handover" }
  | { name: "withdraw_handover" };

export interface EventBodies {
  site_created: {
    site: string;
    engine_version: string;
    site_model_toml: string;
    vocabulary_toml: string;
    packs: PackPin[];
    admins: string[];
  };
  packs_activated: {
    by: string;
    packs: PackPin[];
    now: Timestamp;
    outcome: Outcome;
    rechecks: Recheck[];
    signature: Signature | null;
  };
  role_granted: { by: string; actor: string; role: string; now: Timestamp; outcome: Outcome };
  role_revoked: { by: string; actor: string; role: string; now: Timestamp; outcome: Outcome };
  area_closed: {
    by: string;
    area: string;
    label: string;
    volume: Shape;
    window: TimeWindow;
    now: Timestamp;
    outcome: Outcome;
    rechecks: Recheck[];
  };
  area_reopened: {
    by: string;
    area: string;
    now: Timestamp;
    outcome: Outcome;
    rechecks: Recheck[];
  };
  permit_created: {
    by: string;
    permit: string;
    permit_type: string;
    holder: string;
    volume: Shape;
    window: TimeWindow;
    /** The systems the work needs isolated or live (absent when none). */
    systems?: SystemNeedBody[];
    now: Timestamp;
    outcome: Outcome;
  };
  permit_transitioned: {
    by: string;
    permit: string;
    transition: Transition;
    now: Timestamp;
    outcome: Outcome;
    decision: Decision | null;
    rechecks: Recheck[];
    signature: Signature | null;
    /** Isolation certificates the permit left in this step (absent when none). */
    left?: string[];
  };
  control_confirmed: {
    by: string;
    permit: string;
    control: string;
    now: Timestamp;
    outcome: Outcome;
    signature: Signature | null;
  };
  permit_overridden: {
    by: string;
    permit: string;
    reason: string;
    category: string;
    duration_minutes: number;
    now: Timestamp;
    outcome: Outcome;
    signature: Signature | null;
    rechecks: Recheck[];
  };
  ticked: { now: Timestamp; changed: string[]; outcome: Outcome; rechecks: Recheck[] };
  check_recorded: {
    by: string;
    work_type: string;
    volume: Shape;
    window: TimeWindow;
    now: Timestamp;
    decision: Decision;
  };
  engine_upgraded: { from: string; to: string; now: Timestamp; rechecks: Recheck[] };
  system_defined: IsolationEvent & {
    system: { id: string; name: string; kind: string; serves: string[]; points: unknown[] };
  };
  system_retired: IsolationEvent & { system: string };
  isolation_planned: IsolationEvent & { certificate: string; systems: string[] };
  point_locked: IsolationEvent & { certificate: string; system: string; point: string };
  isolation_verified: IsolationEvent & { certificate: string };
  isolation_joined: IsolationEvent & { certificate: string; permit: string };
  isolation_left: IsolationEvent & { certificate: string; permit: string };
  isolation_removed: IsolationEvent & { certificate: string };
  isolation_lost: IsolationEvent & { certificate: string; reason: string };
  /** `test` is the id assigned (`GT-<n>`), null when the command failed. */
  gas_test_recorded: GasEvent & {
    space: string;
    readings: Record<string, string>;
    instrument: string;
    test: string | null;
  };
  /** `report` is the id assigned (`GR-<n>`), null when the command failed. */
  gas_reported: GasEvent & { space: string; gases: string[]; note: string; report: string | null };
  /** `record` is the id assigned (`TR-<n>`), null when the command failed. */
  training_recorded: {
    by: string;
    actor: string;
    course: string;
    passed_on: string;
    expires_on: string | null;
    certificate_sha256: string;
    record: string | null;
    now: Timestamp;
    outcome: Outcome;
    signature: Signature | null;
  };
  training_withdrawn: {
    by: string;
    record: string;
    reason_sha256: string;
    now: Timestamp;
    outcome: Outcome;
    signature: Signature | null;
  };
}

/** The fields every gas event carries. */
export interface GasEvent {
  by: string;
  now: Timestamp;
  outcome: Outcome;
  rechecks: Recheck[];
  signature: Signature | null;
  /** The state the event produced; read only for the tests and permits it lists. */
  effects?: {
    gas_tests?: { id: string; outcome: { name: "pass" } | { name: "fail"; failed: string[] } | { name: "incomplete"; missing: string[] } }[];
    permits?: { id: string }[];
  } | null;
}

export interface SystemNeedBody {
  system: string;
  need: "isolated" | "live";
}

/** The fields every isolation event carries. */
export interface IsolationEvent {
  by: string;
  now: Timestamp;
  outcome: Outcome;
  rechecks: Recheck[];
  signature: Signature | null;
  /** The state the event produced; read only for the certificates it lists. */
  effects?: {
    certificates?: { id: string; joined: string[] }[];
    permits?: { id: string }[];
  } | null;
}

export type EventKind = keyof EventBodies;

/**
 * The details of a training refusal (`TrainingNotCurrent`: the signer's
 * role; `HolderTrainingNotCurrent`: the permit holder): the courses not
 * current, by id. The event's outcome names only the error.
 */
export interface TrainingRefusal {
  error: string;
  role?: string | null;
  courses: string[];
}

/** A command's 201 answer: the recorded event and its seq, and a training refusal's details. */
export interface Recorded {
  seq: number;
  event: EventBody;
  refusal?: TrainingRefusal | null;
}

/** An event body as serialized: the kind tag plus that kind's fields. */
export type EventBody = { [K in EventKind]: { kind: K } & EventBodies[K] }[EventKind];

export const EVENT_KINDS: readonly EventKind[] = [
  "site_created",
  "packs_activated",
  "role_granted",
  "role_revoked",
  "area_closed",
  "area_reopened",
  "permit_created",
  "permit_transitioned",
  "control_confirmed",
  "permit_overridden",
  "ticked",
  "check_recorded",
  "engine_upgraded",
  "system_defined",
  "system_retired",
  "isolation_planned",
  "point_locked",
  "isolation_verified",
  "isolation_joined",
  "isolation_left",
  "isolation_removed",
  "isolation_lost",
  "gas_test_recorded",
  "gas_reported",
  "training_recorded",
  "training_withdrawn",
];

/**
 * Narrows unknown event data to one kind. Checks the tag and that the
 * fields every consumer relies on are present; deeper shapes are trusted to
 * the server (the contract test pins them).
 */
export function isEventOf<K extends EventKind>(
  kind: K,
  data: unknown,
): data is { kind: K } & EventBodies[K] {
  if (typeof data !== "object" || data === null) return false;
  const d = data as Record<string, unknown>;
  if (d.kind !== kind) return false;
  if (kind === "site_created") return typeof d.site === "string";
  if (typeof d.now !== "string") return false;
  // A system event with no outcome: it records the re-checks it made.
  if (kind === "engine_upgraded") return Array.isArray(d.rechecks);
  if (kind === "check_recorded") return typeof d.decision === "object" && d.decision !== null;
  return typeof d.outcome === "object" && d.outcome !== null;
}
