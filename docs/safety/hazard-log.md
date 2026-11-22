# Hazard log

Software hazards of Permo itself (spec section 15.11): failure modes of the platform
that could make an unsafe state look safe. Requirement ids are in
`docs/safety/requirements.md`. Status is `mitigated (plan N)` or `open (plan N)`,
where plan N is the implementation plan that delivers or will deliver the mitigation.

| Id | Hazard | Mitigation (requirements) | Status |
|----|--------|---------------------------|--------|
| H1 | False green from geometry under-approximation (effect region smaller than the real one) | SR-GEO-001, SR-GEO-002, SR-GEO-003 | mitigated (plan 1) |
| H2 | A module error, panic or absence yields green | SR-ENG-006, SR-ENG-007, SR-ENG-008 | mitigated (plan 1) |
| H3 | Unknown or invalid input is treated as allowed | SR-ENG-004, SR-ENG-005, SR-CNF-005, SR-CNF-006, SR-PCK-001, SR-PCK-002, SR-PCK-003 (plan-mandated mapping; unknown-input evidence is SR-ENG-004/005 plus the pack validation tests below, SR-CNF-005 covers the implicit closure case) | mitigated (plan 1) |
| H4 | Conflicting approvals both succeed | SR-PMT-002, SR-PMT-003 | mitigated (plan 1) |
| H5 | Stale or expired controls and permits are trusted | SR-PMT-004, SR-ENG-010, Review Focus 5 (plan-mandated mapping). SR-PMT-004 covers only unconfirmed controls and SR-ENG-010 ended permit windows before a tick; further staleness evidence rests on the unnumbered tests `control_expiring_exactly_now_is_expired`, `window_end_expires_permit_but_keeps_activity`, `issue_and_resume_refused_after_window_end`; SR-SRV-007 (plan 3a): expiries that fell due while the server was down are applied by each site's startup tick, without waiting for a request | mitigated (plan 1) |
| H6 | A change after approval goes unnoticed | SR-PMT-005, SR-PMT-006 | mitigated (plan 1) |
| H7 | Clock skew across server instances | none yet; plan 3a runs a single server instance per database (an advisory lock refuses a second one), so skew between instances cannot arise yet | open (plan 3b) |
| H8 | Lost or tampered audit events | SR-AUD-001, SR-AUD-002, SR-AUD-003, SR-AUD-004, SR-AUD-005, SR-AUD-006, SR-AUD-007, SR-AUD-008, SR-AUD-009. Residual risk: (1) no external anchor: a database superuser can rewrite the whole chain consistently, or truncate the tail together with the `sites` head, without detection (planned: head-hash anchoring / exported checkpoints, plans 3 and 5); (2) replay is bound to the exact engine version: `SiteCreated` records `engine_version`, a log is replayed only by the engine version that wrote it (`replay_refuses_other_engine_version`), and an engine upgrade needs a migration or re-baseline of existing logs (plan 3). | mitigated (plan 2), residual risk open (plans 3, 5) |
| H9 | Rules changed after the fact (pack files edited after publication) | `altered_pack_files_refused`, `publish_pack_idempotent_and_immutable` (permo-store), `pack_hash_mismatch_refused` (permo-events); unnumbered tests, see below | mitigated (plan 2) |
| H10 | Roles asserted by the caller instead of derived from grants | `roles_come_from_grants_not_caller` (permo-events); unnumbered test, see below | mitigated (plan 2) |
| H11 | Caller-supplied command time: one command far in the future would make every later command `TimeWentBackwards` and freeze the site | The service rejects a command time more than 5 minutes ahead of the server clock (`FutureTime`), without an event; backdating below the last command time is already rejected (`future_command_time_rejected` (permo-service), `command_time_cannot_go_backwards` (permo-events); unnumbered tests). Skew between server instances stays H7. | mitigated (plan 2) |
| H12 | Server process crash loses state (a panicking site actor drops or doubles commands) | SR-SRV-002; the restart reopens the site from the event log, and SR-SRV-001 shows a full server restart keeps a system suspension; SR-SRV-006: an ambiguous append (committed, but the connection was lost) reloads the site from the log instead of leaving it stale | mitigated (plan 3a) |
| H13 | Impersonation via request body (a client names another actor, roles or a time) or via a stale credential | SR-SRV-003, SR-SRV-004 | mitigated (plan 3a) |
| H14 | Silent missed live updates (a subscriber shows a stale, safe-looking picture) | SR-SRV-005; SR-SRV-001 shows a suspension reaching a live subscriber; SR-SRV-006: events recorded by an ambiguous append are published after the reload; a quarantined site ends open streams with an explicit `unavailable` event (`quarantine_ends_open_streams`) | mitigated (plan 3a) |
| H15 | The server is made unavailable, or cannot be stopped, by stalled or numerous clients | SR-SRV-008 (shutdown grace deadline; 10 s header-read timeout, `stalled_header_is_disconnected`); a server-wide concurrency limit (`max_concurrent_requests`, `timeouts_and_concurrency_limit`); live streams capped separately so they cannot starve commands (`max_streams`, SR-SRV-012 `sr_srv_012_streams_cannot_starve_commands`) | mitigated (plan 3a; stream cap plan 3b) |
| H16 | Secrets (the database password) printed in error messages or logs | SR-SRV-009; `ServerConfig`'s `Debug` redacts the database URL; API errors never carry store or SQL details | mitigated (plan 3a) |

## Residual risks (server)

- Single instance only until plan 3b: the server takes a PostgreSQL advisory lock and a
  second instance against the same database is refused; there is no failover.
- Revoking a role does not end a live stream that is already open: membership is checked
  when the stream is opened, so a revoked actor keeps receiving events until it reconnects.
- Open live streams outlive a role revocation, an account disable and a person's erasure:
  authentication and membership are checked when a stream is opened, so the stream keeps
  delivering events until it is closed and the client reconnects (plan 3b).
- A deterministic panic in a tick restarts the site actor; the restart's startup tick panics
  again at once, so such a site is quarantined (5 failures within 60 s). A tick panic that
  recurs less often than that (e.g. one that depends on the time) restarts the actor forever
  without quarantining it.
- Quarantine is lifted only by a site admin (`POST /api/sites/{site}/release`) or a restart;
  while quarantined the site serves nothing (new requests and streams get `503`).
- The latency of the startup tick is bounded by startup: sites are opened one after another
  before the server accepts requests, so with many sites the last one ticks (and the server
  starts answering) only after every earlier site has been replayed.
- Recorded inputs (labels, reasons, shapes) are bounded only by the request body limit
  (`max_body_bytes`, default 1 MiB); per-field caps are plan 3b.
- Live streams have their own server-wide cap (`max_streams`, below
  `max_concurrent_requests`): they cannot starve commands and reads, but one member can
  still take every stream slot and lock other members out of live feeds (`503
  too_many_streams`); per-principal stream caps are plan 3c.
- Loss of the advisory lock's database session is not detected: if the connection holding
  the lock drops, the lock is released while the server keeps running, and a second
  instance could then start and run actors for the same sites (appends stay serialised by
  the per-site sequence check, so the log is not forked, but the two instances contend).

## Personal data in events

Events reference actors only by opaque registered id (SR-AUD-004, SR-AUD-009). The free-text
fields `label` (area closure) and the suspend `reason` are recorded verbatim and cannot be
erased: they must not contain personal data. This is a residual risk, enforced only by
convention until plan 3 adds UI guidance.

## Additional mitigations (tested, not SR-numbered)

Mitigations added during the build that are covered by tests but do not carry an SR id.
Tests are referenced by name.

| Related hazard | Mitigation | Test |
|----------------|------------|------|
| H5, H6 | An issued permit whose window ends becomes Expired but its activity stays in the index until formal close, so the area is not assumed safe. | `window_end_expires_permit_but_keeps_activity` (permits) |
| H5 | Issue and resume are refused after the permit window end. | `issue_and_resume_refused_after_window_end` (permits) |
| H6 | A re-check that turns Conditional attaches the new controls and suspends an Active permit; an Approved permit that turns Red is flagged blocked and unblocked when clear. | `recheck_conditional_attaches_control_and_suspends_active`, `recheck_blocks_then_unblocks_approved` (permits) |
| H5 | Permit windows longer than the pack maximum are rejected. | `window_longer_than_max_rejected` (permits) |
| H3 | Reach definitions reject unknown fields, so a misspelt reach cannot silently become zero. | `reach_rejects_unknown_fields` (spatial), `unknown_field_rejected` (pack load) |
| H3, H1 | A hazard rule without a reach, and a conflict matrix rule without a verdict, are rejected at pack load. | `missing_reach_rejected`, `missing_matrix_verdict_rejected` (pack load) |
| H3 | Hazard tags that are unknown, or created without a definition, are rejected at pack validation; a missing hazard definition at evaluation time is Red. | `unknown_hazard_tag_is_error`, `created_hazard_without_def_is_error` (pack validate), `missing_hazard_def_at_evaluation_is_red` (conflicts) |
| H3 | `area-closed` is implicitly in every work type's `sensitive_to`, so a closure blocks work even if a pack omits the tag. | `work_typed_candidate_is_implicitly_sensitive_to_area_closed` (conflicts) |
| H3 | An invalid time window is Red. | `invalid_window_is_red` (engine) |
| H3 | A permit window whose end is not after its start is rejected at creation. | `inverted_or_empty_window_rejected` (permits) |
| H2 | A constraint whose `id()` panics makes the decision Red (`ConstraintFailure` for `unknown-constraint`). | `constraint_id_panic_is_red` (engine) |
| H6 | A gated activity without a work type re-checks Red (`InvalidInput`) instead of being skipped. | `recheck_all_covers_every_gated_sorted_and_sees_neighbours` (engine) |
| H5 | An ended permit blocks its area through the runtime before any tick. | `ended_permit_blocks_before_any_tick` (runtime) |
| H3 | Site model rejects unknown fields, missing parents, parent cycles and invalid shapes. | `unknown_fields_rejected`, `missing_parent_rejected`, `parent_cycle_rejected`, `invalid_shape_and_duplicate_rejected` (zones) |
| H1-H6 | Canonical scenarios in `scenarios/*.toml` (gas leak blocks hot work, sparks to floor below, area closure suspends, concurrent requests, fire watch, expired permit keeps area, suspended resume re-check, completion re-checks neighbours, missing matrix entry) are run end to end by the CLI. | `all_shipped_scenarios_pass`, `broken_matrix_scenario_errors`, `scenario_step_failure_is_reported` (permo-cli) |
| H8 | Events cannot be truncated, updated or deleted through the store; `TRUNCATE` is refused. | `truncate_is_refused`, `events_are_append_only` (permo-store) |
| H8 | Concurrent appends at the same sequence: exactly one wins, the other is refused. | `concurrent_appends_one_wins` (permo-store) |
| H8 | Stored payloads that are not in canonical form are rejected on decode. | `decode_rejects_non_canonical_payloads` (permo-events) |
| H8, H9 | A command whose pack cannot be resolved is rejected and records no event. | `pack_unavailable_rejected_without_event` (permo-events) |
| H8 | A failed append leaves the in-memory state, sequence number and clock unchanged. | `failed_append_leaves_state_unchanged` (permo-service) |
| H9 | A published pack's files must hash to the pin; altered files are refused and re-publishing identical content is idempotent. | `altered_pack_files_refused`, `publish_pack_idempotent_and_immutable` (permo-store), `pack_hash_mismatch_refused` (permo-events) |
| H10 | Roles are derived from recorded grants, so a caller cannot approve without the grant. | `roles_come_from_grants_not_caller` (permo-events) |
| H8 | Chain verification reads the events and the `sites` head in one `REPEATABLE READ READ ONLY` snapshot, so a concurrent append never causes a false `HeadMismatch`. | `verify_never_fails_under_concurrent_appends`, `verify_reads_one_snapshot` (permo-store) |
| H8 | Chain verification decodes every payload canonically and requires the current schema version, so `events verify` catches unreplayable logs. | `undecodable_payload_detected`, `unsupported_schema_detected` (permo-store) |
| H8, H9 | A pack whose stored files no longer match their hash during activation surfaces as a store error (tamper signal), never as "pack unavailable". | `tampered_pack_files_surface_as_store_error` (permo-service) |
| H8 | A failed (non-forbidden) admin activation is recorded with its packs loadable, so the site reopens. | `failed_admin_activation_reopens` (permo-service) |
| H8 | A log is replayed only by the engine version that wrote it. | `replay_refuses_other_engine_version` (permo-events) |
