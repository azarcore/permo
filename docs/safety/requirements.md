# Safety requirements

Stable ids for Permo's safety requirements (spec section 15.11). Each requirement is
proven by a test whose function name starts with the lower-cased id, with dashes
replaced by underscores (for example `SR-ENG-003` is proven by `sr_eng_003_...`).
`scripts/trace.sh` checks that every id below has such a test and fails otherwise.

Spec references are to `docs/design/2026-11-22-permo-platform-design.md`.

## Decision engine (SR-ENG)

| Id | Requirement | Spec | Proving test |
|----|-------------|------|--------------|
| SR-ENG-001 | Verdict join is monotone: the joined verdict is never lower in the lattice (Green < Conditional < Red) than either input. | 7.2 step 5, 7.3 | `sr_eng_001_join_is_monotone` |
| SR-ENG-002 | Verdict join is commutative: the order in which constraint results are combined does not change the outcome. | 7.2 step 5 | `sr_eng_002_join_commutative` |
| SR-ENG-003 | Verdict join is associative: grouping of constraint results does not change the outcome. | 7.2 step 5 | `sr_eng_003_join_associative` |
| SR-ENG-004 | A check for an unknown work type is Red with reason `UnknownWorkType`, carries the active pack refs and the evaluation time, and is never allowed. | 7.2 step 1 | `sr_eng_004_unknown_work_type_is_red` |
| SR-ENG-005 | A check with invalid geometry (inverted box, NaN coordinate) is Red with reason `InvalidInput`. | 7.2 step 1 | `sr_eng_005_invalid_geometry_is_red` |
| SR-ENG-006 | A constraint that returns an error makes the decision Red with reason `ConstraintFailure` naming that constraint, even when other constraints are Green. | 7.2 step 5 | `sr_eng_006_constraint_error_is_red` |
| SR-ENG-007 | A constraint that panics makes the decision Red with reason `ConstraintFailure` naming that constraint; the panic does not escape the engine. | 7.2 step 5 | `sr_eng_007_constraint_panic_is_red` |
| SR-ENG-008 | An engine cannot be constructed with zero constraints (an empty engine would otherwise be vacuously Green). | 7.2 step 4, 7.3, 2 (anti-goals: false green) | `sr_eng_008_engine_requires_a_constraint` |
| SR-ENG-009 | Adding a constraint to an engine never lowers the decision verdict for the same request and site. | 2 (anti-goals: modules only add restriction), 7.3 | `sr_eng_009_adding_constraint_never_relaxes` |

## Geometry (SR-GEO)

| Id | Requirement | Spec | Proving test |
|----|-------------|------|--------------|
| SR-GEO-001 | Inflating a shape by a reach yields a region whose bounding box contains the bounding box of the original shape (box, cylinder, prism). | 7.2 step 2, 15.3 | `sr_geo_001_inflation_contains_original` |
| SR-GEO-002 | The `intersects` test is symmetric: swapping its arguments never changes the result (box and cylinder). | 7.2 step 3 | `sr_geo_002_intersects_symmetric` |
| SR-GEO-003 | For boxes, whenever the bounding boxes overlap `intersects` returns true; there is no false negative on overlap. | 7.2 step 2, 15.3 | `sr_geo_003_no_false_negative_on_aabb_overlap_for_boxes` |

## Conflicts (SR-CNF)

| Id | Requirement | Spec | Proving test |
|----|-------------|------|--------------|
| SR-CNF-001 | Hot work requested near existing gas-line work is Red, with a `flammable-atmosphere` hazard conflict and a matrix `Forbidden` reason, each related to the gas activity and attributed to its constraint. | 15.1 | `sr_cnf_001_hot_work_near_gas_line_work_is_red` |
| SR-CNF-002 | Hot work requested beyond the hazard reach of gas-line work is Green with no reasons (reach is not over-extended). | 15.1, 15.3 | `sr_cnf_002_hot_work_beyond_reach_is_green` |
| SR-CNF-003 | Sparks from hot work reach the floor below: hot work on a level conflicts with gas-line work one floor down through the `sparks` hazard, not `ignition`. | 15.3 | `sr_cnf_003_sparks_reach_floor_below` |
| SR-CNF-004 | Gas from gas-line work reaches the floor below: hot work one floor down conflicts through `flammable-atmosphere`, not `sparks` or `ignition`. | 15.3 | `sr_cnf_004_gas_reaches_floor_below` |
| SR-CNF-005 | An area closure (an activity without a work type creating `area-closed`) makes an overlapping work request (e.g. general maintenance inside the closed volume) Red with reason `AreaClosed`, attributed to the hazard constraint and related to the closure. | 15.1 | `sr_cnf_005_area_closed_blocks_everything` |

## Permits (SR-PMT)

| Id | Requirement | Spec | Proving test |
|----|-------------|------|--------------|
| SR-PMT-001 | A transition attempted by an actor without the pack-required role is refused with `Forbidden` naming the needed role (e.g. the requester role cannot approve a permit). | 9 Permit lifecycle (signatures required per transition), 15.5 | `sr_pmt_001_wrong_role_forbidden` |
| SR-PMT-002 | Approving a permit that conflicts with an already approved permit is refused with `Blocked` (Red decision); the permit stays Requested and creates no activity. | 7.4, 9 Permit lifecycle (approve is gated by the engine) | `sr_pmt_002_conflicting_approval_blocked` |
| SR-PMT-003 | Of two conflicting requested permits, the first approval succeeds and the second is `Blocked` and stays Requested (decisions are serialised against the latest state; requests alone do not reserve space). | 7.4, 9 Permit lifecycle (approve is gated; approved work reserves space) | `sr_pmt_003_second_of_two_conflicting_requests_blocked` |
| SR-PMT-004 | A permit with an unconfirmed control cannot be issued (`ControlsNotConfirmed`); only the pack's confirming role may confirm a control, and confirmation is required before issue. | 15.2 | `sr_pmt_004_issue_requires_confirmed_controls` |
| SR-PMT-005 | A re-check after a new closure moves an Active permit to Suspended by system with the decision reasons, the permit keeps its space reserved, a later green re-check does not resume it, and resume is itself gated by a fresh check. | 15.4, 15.2 (resume), 9 Permit lifecycle | `sr_pmt_005_recheck_suspends_active_permit` |
