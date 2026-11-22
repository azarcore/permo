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
| SR-ENG-010 | A gated (permit) activity whose window has ended keeps blocking its area, as if open-ended, in checks and re-checks until it is removed, whether or not an expiry tick has run (e.g. an Active permit over 08:00-10:00 makes a 10:05 request in its area Red). | 7.5, 2 (anti-goals: stale input yields red) | `sr_eng_010_ended_gated_activity_blocks_until_removed` |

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
| SR-CNF-006 | A work type that no loaded pack defines never falls through to "unspecified": the matrix constraint makes a candidate with an unknown work type Red with reason `UnknownWorkType`, and the site refuses to index an activity whose work type is unknown or whose `sensitive_to` names a hazard tag with no definition in the active packs. | 7.2 step 1, 15.1, 15.6, 2 (anti-goals: unknown input yields red) | `sr_cnf_006_unknown_work_type_in_matrix_is_red`, `sr_cnf_006_site_rejects_unknown_work_type_and_sensitivity` |

## Permits (SR-PMT)

| Id | Requirement | Spec | Proving test |
|----|-------------|------|--------------|
| SR-PMT-001 | A transition attempted by an actor without the pack-required role is refused with `Forbidden` naming the needed role (e.g. the requester role cannot approve a permit). | 9 Permit lifecycle (signatures required per transition), 15.5 | `sr_pmt_001_wrong_role_forbidden` |
| SR-PMT-002 | Approving a permit that conflicts with an already approved permit is refused with `Blocked` (Red decision); the permit stays Requested and creates no activity. | 7.4, 9 Permit lifecycle (approve is gated by the engine) | `sr_pmt_002_conflicting_approval_blocked` |
| SR-PMT-003 | Of two conflicting requested permits, the first approval succeeds and the second is `Blocked` and stays Requested (decisions are serialised against the latest state; requests alone do not reserve space). | 7.4, 9 Permit lifecycle (approve is gated; approved work reserves space) | `sr_pmt_003_second_of_two_conflicting_requests_blocked` |
| SR-PMT-004 | A permit with an unconfirmed control cannot be issued (`ControlsNotConfirmed`); only the pack's confirming role may confirm a control, and confirmation is required before issue. | 15.2 | `sr_pmt_004_issue_requires_confirmed_controls` |
| SR-PMT-005 | A re-check after a new closure moves an Active permit to Suspended by system with the decision reasons, the permit keeps its space reserved, a later green re-check does not resume it, and resume is itself gated by a fresh check. | 15.4, 15.2 (resume), 9 Permit lifecycle | `sr_pmt_005_recheck_suspends_active_permit` |
| SR-PMT-006 | Any permit transition that adds, removes or replaces the permit's activity re-checks the neighbouring permits over its old and new reach; in particular `Complete`, which keeps the activity open-ended until close, immediately suspends (by system) an Active neighbour it now overlaps. | 15.4, 7.5 | `sr_pmt_006_complete_rechecks_neighbours` |
| SR-PMT-007 | Activating a new pack version re-checks every gated activity against the new rules, in the runtime and in the recorded service: a stricter matrix verdict or newly created and sensitive hazard tags turn affected Active permits Red, and the service records the activation with its re-check outcomes, suspends the affected permits by system, and reproduces that state when the site is reopened from the log. | 15.4, 8.2, 10 | `sr_pmt_007_pack_activation_rechecks_site`, `sr_pmt_007_activation_applies_new_hazard_tags` (permo-runtime), `sr_pmt_007b_activation_recorded_and_replayed` (permo-service) |

## Packs (SR-PCK)

| Id | Requirement | Spec | Proving test |
|----|-------------|------|--------------|
| SR-PCK-001 | Ids are unambiguous: a duplicate work type, hazard tag, control kind, role or permit type id within one pack is a validation error naming the file and id, and a control kind defined by more than one pack of a site's pack set is accepted only when all definitions are identical; differing definitions are rejected naming the kind, the packs and the differing field (ruling R18, relaxed in plan 2). | 8.2, 15.6 | `sr_pck_001_duplicate_ids_within_a_pack_are_errors`, `sr_pck_001_differing_shared_control_kind_rejected` |
| SR-PCK-002 | A `conditional` verdict with no controls (in a matrix rule, a hazard definition or a cross-pack matrix rule) is a validation error; it would otherwise behave like `allowed`. | 15.2, 8.2, 2 (anti-goals: false green) | `sr_pck_002_conditional_without_controls_is_error` |
| SR-PCK-003 | A pack's `area-closed` hazard definition must have verdict `forbidden`; any other verdict is a validation error (it would make every area closure a no-op). | 15.1, 8.2 | `sr_pck_003_area_closed_hazard_must_be_forbidden` |

## Audit log (SR-AUD)

| Id | Requirement | Spec | Proving test |
|----|-------------|------|--------------|
| SR-AUD-001 | Replaying a recorded event log re-executes every event and requires the re-produced event to equal the stored one byte for byte; the replayed state (permit states and last decisions, roles, active packs, sequence number, last clock value, site) equals the live state. | 10 | `sr_aud_001_replay_reproduces_every_outcome` |
| SR-AUD-002 | An event whose recorded outcome or decision has been altered (an issued permit rewritten as approved, a blocked approval's red verdict rewritten as green) makes replay fail with a divergence reported at that event's sequence number. | 10, 15.11 | `sr_aud_002_altered_outcome_detected` |
| SR-AUD-003 | Chain verification detects a tampered event payload: altering the stored payload of an event makes `verify_chain` report a hash mismatch at that sequence number. | 10 | `sr_aud_003_tampered_payload_detected` |
| SR-AUD-004 | Erasing an actor's personal data leaves the hash chain verifying with an unchanged result and the log replaying to the same sequence, because events reference actors only by opaque id. | 15.7 | `sr_aud_004_erasure_keeps_chain_and_replay` |
| SR-AUD-005 | Every shipped canonical scenario can be recorded through the event store and replayed: its recorded steps are followed by a successful replay step, the site's chain verifies with more than the creation event, and a scenario whose pack does not load creates no site and publishes no pack. | 10, 13 | `sr_aud_005_all_scenarios_record_and_replay` |
| SR-AUD-006 | Every finite coordinate of a recorded shape survives the canonical encoding bit for bit (box, prism, cylinder, sphere and union volumes of arbitrary finite values), so a stored event always passes its canonical check on reopen; a site holding a check at x = 957.6000000000001 reopens. | 10 | `sr_aud_006_finite_shapes_round_trip`, `sr_aud_006_known_float_round_trips` (permo-events), `sr_aud_006_check_with_long_float_reopens` (permo-service) |
| SR-AUD-007 | A command whose event could not be replayed is rejected without an event and leaves the site unchanged: a command volume that fails shape validation (NaN, ±infinity) or nests unions deeper than 16, or a command time or window bound outside the years 1970..=9999, is `InvalidInput`; any produced event that does not decode back to itself is `Unrecordable`. The site still replays and reopens. | 10 | `sr_aud_007_non_finite_volume_rejected_without_event`, `sr_aud_007_deep_union_rejected_without_event`, `sr_aud_007_out_of_range_year_rejected_without_event`, `sr_aud_007_unrecordable_body_detected` (permo-events), `sr_aud_007_unrecordable_input_rejected_and_site_reopens` (permo-service) |
| SR-AUD-008 | Pack activation resolves and hash-checks every requested pin for every actor before authorisation: an unavailable pin is `PackUnavailable` without an event even for a non-admin, a non-admin's valid pin is recorded as `Forbidden`, and the site reopens (replay does not re-resolve a forbidden activation, and the store resolver loads no pins from forbidden activations). | 10, 8.2 | `sr_aud_008_non_admin_activation_resolves_pins_first` (permo-events), `sr_aud_008_resolver_skips_forbidden_activation_pins` (permo-store), `sr_aud_008_non_admin_activation_with_bogus_pin_rejected` (permo-service) |
| SR-AUD-009 | The service records only registered actor ids: a command whose acting actor, grantee, permit holder or handover target, or a site whose admin, is not a registered actor or has been erased is rejected with `UnknownActor` and writes nothing. | 15.7 | `sr_aud_009_unknown_actor_rejected`, `sr_aud_009_erased_actor_rejected_as_holder_and_grantee` (permo-service) |

## Server (SR-SRV)

| Id | Requirement | Spec | Proving test |
|----|-------------|------|--------------|
| SR-SRV-001 | Over a real server (HTTP on a TCP port): when the area authority closes an area over an Active hot-work permit, a live-stream subscriber (the holder) receives the `area_closed` event, in sequence after the permit's own events, whose re-checks include `permit:hot` with a red decision; the permit's state endpoint then reports `suspended_system`; after the whole server is stopped and a new instance is started against the same database, the permit still reports `suspended_system` and the site head is unchanged. | 15.4 | `sr_srv_001_end_to_end_suspension_reaches_live_feed` (permo-server) |
| SR-SRV-002 | A site actor that panics while executing a command is restarted by the supervisor from the event log: the failed command is reported as stopped, the next command succeeds at the next sequence number with the earlier state intact, and the log holds exactly one event per successful command (none lost, none duplicated) with a verifying hash chain. | 7.4, 10 | `sr_srv_002_actor_crash_restarts_from_log` (permo-server) |
| SR-SRV-003 | A client cannot choose the acting actor, roles or time: a request body carrying `actor`, `by`, `roles` or `now`, at the top level or nested (in a volume, a corner, a window or a transition), is refused with `422 invalid_input` naming the path and records nothing; recorded events carry the authenticated actor and the injected server clock's time. | 15.11, 15.5 | `sr_srv_003_client_cannot_choose_actor_or_time` (permo-server) |
| SR-SRV-004 | Disabling an account, or erasing its person, makes every existing token and the password stop authenticating; erasure disables the account and revokes all its tokens, and an erased actor cannot be given a new account. | 15.7 | `sr_srv_004_disabled_or_erased_account_tokens_rejected` (permo-store) |
| SR-SRV-005 | A live-stream subscriber that falls behind the broadcast buffer is never silently skipped forward: it receives an explicit `resync` frame naming the number of missed events and the last sequence delivered, the stream then closes, and reconnecting with `from=<last seq>` delivers every missed event in order. | 15.4 | `sr_srv_005_lagging_subscriber_gets_resync` (permo-server) |
| SR-SRV-006 | A command whose append fails ambiguously (the database committed the event but the connection was lost before the server learned it) is answered `503 outcome_unknown`; the site actor reloads from the event log, publishes every event the log gained to live subscribers in order before answering, its reads then match the log, and a retry is recorded once as a new command at the next sequence number with a verifying chain. | 7.4, 10, 15.4 | `sr_srv_006_ambiguous_commit_reloads_and_publishes` (permo-server) |
| SR-SRV-007 | Expiries that fall due while the whole server is down are applied at startup without any client request: every site is opened when the server starts and its actor ticks immediately, so an Active permit whose window ended is recorded expired (a `ticked` event) within one second of the server starting, and a subscriber resuming from its last seq receives it. | 7.3, 15.4 | `sr_srv_007_startup_tick_applies_expiries` (permo-server) |
| SR-SRV-008 | A stalled client (one that never finishes its request headers) cannot block a graceful shutdown: open connections are abandoned after the configured grace period and the server stops; independently, such a client is disconnected after the 10 s header-read timeout. | 15.11 | `sr_srv_008_stalled_connection_cannot_block_shutdown` (permo-server) |
| SR-SRV-009 | Configuration errors never print a value from the configuration file (the database URL may hold a password): a malformed or mistyped file is reported with the parser's message stripped of quoted values, plus line and column. | 15.7, 15.11 | `sr_srv_009_config_errors_never_print_secrets` (permo-server) |
