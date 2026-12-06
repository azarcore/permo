// Restates: platform design §9 permit lifecycle and handover, §15.4
// (suspended by the system on a red re-check; resume needs a passing
// re-check and the resume signature); modules/permo-mod-permits book.rs
// `is_valid` (which step is allowed from which state: cancel from draft or
// approved only, reject from requested, complete from active, close from
// awaiting close or expired); SR-ENG-010 (an ended permit keeps blocking its
// area until closed), SR-PMT-005 (a green re-check does not resume a
// suspended permit; resume is gated by a fresh check), SR-PMT-006 (a
// completed permit keeps blocking until closed), SR-PMT-008 (handover takes
// both parties; offer, accept, withdraw), SR-OVR-001 (a permit suspended
// under an override from Requested must be approved before resume),
// SR-OVR-001 (overridden work is not suspended by red re-checks before
// expiry), SR-GAS-006 and SR-ISO-009 (unsafe air, gas evidence and a live
// lockout still suspend it), SR-ISO-002 (a lost isolation suspends joined
// work, overridden too; Resume refused while joined to a lost isolation), SR-ISO-004
// (an expired permit keeps its isolations; closed, cancelled or rejected
// leaves them), SR-GAS-009 (a pass running out suspends the work),
// SR-CMP-003 (stopping work never needs training), SR-CMP-005/006 (holder
// training at Resume and AcceptHandover; a lapse does not suspend running
// work); permit_types.toml approvals.

import type { Article } from "../model";

export const runningWork: Article = {
  id: "running-work",
  kind: "guide",
  title: "Running work",
  summary: "Suspend, resume, hand over, complete, close, cancel and reject a permit",
  keywords: ["permit", "suspend", "stop", "resume", "restart", "hand over", "handover", "accept", "complete", "finish", "close", "cancel", "reject", "expired", "suspended by the system", "waiting on"],
  audience: ["requester", "area-authority", "issuer"],
  screens: ["permit"],
  body: [
    {
      kind: "p",
      text: "A permit page shows the permit's id and title, a step bar (Requested, Approved, Active, Closed), and the Waiting on panel with the steps the server allows you now. Its details, controls, isolations, last decision and history are beside it. Every step is signed.",
    },
    {
      kind: "p",
      text: "Suspend stops the work at once. Give a reason; everyone on the permit must stop safely until it is resumed. Stopping work never needs current training.",
    },
    {
      kind: "p",
      text: "Permo also suspends work by itself when the work is no longer safe: a new clash, a closed area, unsafe air nearby, a lost isolation, a control or gas test that ran out. The step bar says \"suspended by the system\" and the last decision says why. It never resumes by itself, even once the cause is gone. Work under an emergency override is the exception: a new clash or a closed area does not suspend it, so suspend it by hand if it must stop. Unsafe air, a gas test that no longer counts, a lost isolation or a lockout of a system it needs live still suspend it.",
    },
    {
      kind: "p",
      text: "Resume lets suspended work continue. Permo checks it again first. Resume is refused while the safety check says not allowed, while a control is not confirmed, a system is not under a verified isolation the permit has joined, a room has no passing gas test, the permit is still joined to an isolation reported lost, or the holder's training is not current. A permit first suspended under an emergency override before it was approved must be approved by an area authority before it can be resumed.",
    },
    {
      kind: "steps",
      items: [
        "Hand over: the holder chooses Hand over, picks the person and signs. Nothing changes yet: the offer waits.",
        "Accept handover: the person offered accepts and signs, and becomes the holder. Their training must be current where the permit type needs it.",
        "Until then, the holder can withdraw the offer. An offer ends by itself if the permit completes, expires or is overridden.",
      ],
    },
    {
      kind: "p",
      text: "Complete work says the work is finished and the area is left safe. The permit then waits for close and still holds its space. Close is done by the area authority after inspecting the area. A permit whose time ran out shows as expired: it still holds its space and its isolations until it is closed.",
    },
    {
      kind: "p",
      text: "Cancel ends a draft or an approved permit before work starts. Reject turns down a requested permit. Work under way is stopped with Suspend, or finished with Complete work.",
    },
    {
      kind: "who",
      roles: ["area-authority", "issuer"],
      text: "Suspend a permit.",
    },
    { kind: "who", roles: ["issuer"], text: "Resume a suspended permit." },
    {
      kind: "who",
      roles: ["requester"],
      text: "Hand over, accept a handover, withdraw an offer, and complete work.",
    },
    { kind: "who", roles: ["area-authority"], text: "Close a permit, or reject a requested one." },
    { kind: "who", roles: ["requester", "area-authority"], text: "Cancel a draft or an approved permit." },
    { kind: "links", articles: ["approving-and-issuing", "signing", "emergency-override", "isolations", "gas-tests"] },
  ],
};
