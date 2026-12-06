import type { Article } from "../../model";
import { unsafeFloor } from "./gas";
import {
  isolationInUse,
  isolationNotVerified,
  isolationRequired,
  joinOrLeaveRefused,
  joinedToLostIsolation,
  notHolder,
} from "./isolations";
import {
  atmosphereUnsafeRefusal,
  gasEvidenceMissing,
  invalidOverride,
  overrideBlocked,
  systemLockedOutRefusal,
} from "./overrides";
import { buttonMissing, generic, noRoleAtThisSite, whoCanFixThis, whyRed } from "./overview";
import { blocked, controlsNotConfirmed, evidenceLinked, forbidden, invalidTransition } from "./permit-steps";
import {
  reasonAreaClosed,
  reasonAtmosphereUnsafe,
  reasonConstraintFailure,
  reasonControlExpired,
  reasonControlMissing,
  reasonHazard,
  reasonInvalidInput,
  reasonMatrixConditional,
  reasonMatrixForbidden,
  reasonNoLevelData,
  reasonSystemLockedOut,
  reasonUnknownHazard,
  reasonUnknownWorkType,
} from "./reasons";
import {
  formInput,
  lastAdmin,
  noLongerExists,
  notInSiteRules,
  packActivationRefused,
  setupProblem,
  signingRefused,
} from "./site";
import {
  holderTrainingNotCurrent,
  selfRecording,
  trainingExpiredWhatCanIDo,
  trainingNotCurrent,
  trainingRecordRefused,
} from "./training";

/** The FAQ: stuck moments first, then refusals, then reasons, then the fallback. */
export const FAQ: readonly Article[] = [
  whyRed,
  buttonMissing,
  trainingExpiredWhatCanIDo,
  unsafeFloor,
  whoCanFixThis,
  noRoleAtThisSite,
  // Refusals of a step.
  forbidden,
  trainingNotCurrent,
  holderTrainingNotCurrent,
  invalidTransition,
  blocked,
  controlsNotConfirmed,
  evidenceLinked,
  isolationNotVerified,
  joinedToLostIsolation,
  notHolder,
  isolationRequired,
  joinOrLeaveRefused,
  isolationInUse,
  gasEvidenceMissing,
  atmosphereUnsafeRefusal,
  systemLockedOutRefusal,
  invalidOverride,
  overrideBlocked,
  selfRecording,
  trainingRecordRefused,
  signingRefused,
  formInput,
  noLongerExists,
  notInSiteRules,
  lastAdmin,
  packActivationRefused,
  setupProblem,
  // Reasons of a verdict.
  reasonHazard,
  reasonMatrixForbidden,
  reasonMatrixConditional,
  reasonAreaClosed,
  reasonAtmosphereUnsafe,
  reasonSystemLockedOut,
  reasonControlMissing,
  reasonControlExpired,
  reasonConstraintFailure,
  reasonInvalidInput,
  reasonUnknownWorkType,
  reasonUnknownHazard,
  reasonNoLevelData,
  generic,
];

export { generic };
