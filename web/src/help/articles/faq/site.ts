// FAQ: refusals about input, the site's rules, signing and site set-up.
// Restates: SR-SIG-001 (SignatureRequired when the packs define no
// statement; StatementMismatch when the statement shown differs;
// ReauthenticationStale outside the 120 s), SR-SIG-002 (two-minute,
// single-use password confirmation); SR-AUD-007 (an invalid place or time
// changes nothing), SR-ENG-008 / permo-engine `EngineError` and
// permo-module `RegistryError` (set-up faults: Engine, Registry),
// permo-engine `SiteError` (Site: an id already used, a volume, time
// window, hazard or work type the site can't hold), permo-mod-isolations
// `IsolationError` (InvalidId, InvalidSystem, DuplicateSystem,
// DuplicateCertificate, NoSystems, Unknown*), permo-mod-gas-tests
// `GasError` (UnknownSpace, UnknownGas, NoGases, NoGasNamed), SR-GAS-013
// (a floor test is refused as UnknownSpace where the rules don't mark
// floors), permo-mod-competency `CompetencyError` (UnknownCourse,
// UnknownTrainingRecord), book.rs `PermitError` (UnknownPermit,
// UnknownPermitType, WindowTooLong, InvalidWindow), permits
// `max_duration_hours`; SR-AUD-008 and permo-events state.rs (pack
// activation: InvalidPack), SR-ISO-010 (IsolationStatementsMissing),
// SR-GAS-010 (GasStatementsRequired), runtime `GasPacksConflict` (ruling
// P2), state.rs `revoke` (LastAdmin) and SR-CMP-008 (admin-only actions);
// web/src/copy.ts copy.outcome.errors / hints for each name below.

import type { Article } from "../../model";
import { ARole, aRole } from "./words";

export const noLongerExists: Article = {
  id: "no-longer-exists",
  kind: "faq",
  title: "Why does it say this does not exist?",
  summary: "It no longer exists, or the id was typed wrong",
  keywords: ["does not exist", "not found", "unknown", "missing", "wrong id", "typo", "gone"],
  audience: "everyone",
  answers: [
    "UnknownPermit",
    "UnknownSpace",
    "UnknownSystem",
    "UnknownCertificate",
    "UnknownPoint",
    "UnknownArea",
    "UnknownTrainingRecord",
  ],
  body: [
    {
      kind: "p",
      text: "The permit, space, system, isolation, isolation point, closed area or training record named here doesn't exist on this site. It may have been typed wrong, or changed since your screen last updated. Nothing was changed.",
    },
    {
      kind: "p",
      text: "Pick it from the list on screen rather than typing its id, and try again.",
    },
    {
      kind: "p",
      text: "A gas test of a whole floor is refused this way where the site's rules don't mark floors: test each room instead.",
    },
    { kind: "links", articles: ["getting-around"] },
  ],
};

export const notInSiteRules: Article = {
  id: "not-in-site-rules",
  kind: "faq",
  title: "Why does it say the site's rules don't define this?",
  summary: "A permit type, course or gas the site's rule packs don't have",
  keywords: ["rule packs", "not defined", "permit type", "course", "gas", "no gases", "rules"],
  audience: "everyone",
  answers: ["UnknownPermitType", "UnknownCourse", "UnknownGas", "NoGases"],
  body: [
    {
      kind: "p",
      text: "The site's rule packs set the permit types, courses and gases this site uses. What was named here is not among them, or the rules define no gases at all. Nothing was changed.",
    },
    {
      kind: "p",
      text: (ctx) =>
        `Pick from the lists on screen. If what you need is missing, ask ${aRole(ctx, "site-admin")}, who looks after the site's rules.`,
    },
    { kind: "links", articles: ["who-can-fix-this"] },
  ],
};

export const signingRefused: Article = {
  id: "signing-refused",
  kind: "faq",
  title: "Why was my signature refused?",
  summary: "The password confirmation was too old, the statement changed, or there is no statement",
  keywords: ["signature", "sign", "password", "statement changed", "too old", "re-enter", "statement"],
  audience: "everyone",
  answers: ["ReauthenticationStale", "StatementMismatch", "SignatureRequired"],
  body: [
    {
      kind: "p",
      text: "Your password confirmation lasts two minutes and counts once. If it was too old when the step was recorded, enter your password again and sign promptly.",
    },
    {
      kind: "p",
      text: "If the statement changed while you were reading it, read the new statement and sign it.",
    },
    {
      kind: "p",
      text: (ctx) =>
        `If the site's rule packs define no statement for this action, it can't be signed at all. Ask ${aRole(ctx, "site-admin")} to check the packs.`,
    },
    {
      kind: "note",
      text: "A refused signature changes nothing, and it is recorded. Sign only as yourself.",
    },
    { kind: "links", articles: ["signing"] },
  ],
};

export const formInput: Article = {
  id: "form-input",
  kind: "faq",
  title: "Why is something I entered not valid?",
  summary: "A time, place, id, system or gas in the form that Permo can't accept",
  keywords: ["not valid", "invalid", "time window", "too long", "volume", "id", "duplicate", "already exists", "system", "points", "gas"],
  audience: "everyone",
  answers: [
    "InvalidWindow",
    "WindowTooLong",
    "Geometry",
    "InvalidId",
    "InvalidSystem",
    "DuplicateSystem",
    "DuplicateCertificate",
    "NoSystems",
    "NoGasNamed",
    "Site",
  ],
  body: [
    {
      kind: "p",
      text: "Something in the form can't be accepted, so nothing was changed. Fix it and try again.",
    },
    {
      kind: "p",
      text: "Time: the end must come after the start, and the permit type sets the longest time a permit may run.",
    },
    {
      kind: "p",
      text: "Place: the box or volume must be a real shape, with each corner the right way round. Picking a space from the list avoids this.",
    },
    {
      kind: "p",
      text: "Ids: an id can't be empty or contain a colon or a comma, and must not already be used on this site, for example by another isolation or closed area.",
    },
    {
      kind: "p",
      text: "Systems and isolations: a system needs at least one isolation point and one space it serves, and is named only once. An isolation needs at least one system.",
    },
    {
      kind: "p",
      text: "Gas reports: name at least one gas.",
    },
    { kind: "links", articles: ["requesting-a-permit", "isolations", "gas-tests"] },
  ],
};

export const packActivationRefused: Article = {
  id: "pack-activation-refused",
  kind: "faq",
  title: "Why can't these rule packs be activated?",
  summary: "The packs don't work together, or would drop statements still in use",
  keywords: ["rule packs", "activate", "packs", "statements", "gases", "isolation statements"],
  audience: ["site-admin"],
  answers: ["InvalidPack", "GasPacksConflict", "GasStatementsRequired", "IsolationStatementsMissing"],
  body: [
    {
      kind: "p",
      text: "Nothing changed: the site keeps its current rules.",
    },
    {
      kind: "p",
      text: "The packs may not work together, for example a shared control defined differently in two packs, or more than one pack defining gases.",
    },
    {
      kind: "p",
      text: "While any isolation is not removed, the new packs must keep every isolation statement, so a loss report, a leave and a removal can still be signed. Remove every isolation first, or choose packs that keep them.",
    },
    {
      kind: "p",
      text: "While any room has unsafe air, the new packs must keep the gases, the gas test control and the gas test statements, so a passing test can still clear it.",
    },
    { kind: "who", roles: ["site-admin"], text: "Activate rule packs." },
    { kind: "links", articles: ["who-can-fix-this"] },
  ],
};

export const setupProblem: Article = {
  id: "setup-problem",
  kind: "faq",
  title: "Why could the safety engine not evaluate this?",
  summary: "A fault in how Permo is set up for this site, not something to fix on site",
  keywords: ["engine", "could not evaluate", "rule packs do not allow", "set up", "fault"],
  audience: "everyone",
  answers: ["Engine", "Registry"],
  body: [
    {
      kind: "p",
      text: "Permo's set-up for this site has a fault: its safety engine or its rule packs could not be loaded as needed. Nothing was changed.",
    },
    {
      kind: "p",
      text: (ctx) => `${ARole(ctx, "site-admin")} needs to know: tell them what you were doing.`,
    },
    { kind: "links", articles: ["who-can-fix-this"] },
  ],
};

export const lastAdmin: Article = {
  id: "last-admin",
  kind: "faq",
  title: "Why can't the last site admin be removed?",
  summary: "The site must keep at least one site admin",
  keywords: ["site admin", "last admin", "revoke", "remove role"],
  audience: ["site-admin"],
  answers: ["LastAdmin"],
  body: [
    {
      kind: "p",
      text: "The site must keep at least one site admin, so that someone can always give roles and record training. The last site admin's role can't be removed.",
    },
    {
      kind: "p",
      text: "Give the site admin role to another person first, then remove it.",
    },
    { kind: "who", roles: ["site-admin"], text: "Give and remove roles." },
    { kind: "links", articles: ["who-can-fix-this"] },
  ],
};
