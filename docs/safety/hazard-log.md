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
| H7 | Clock skew across server instances | Event time comes from the database clock inside the site's locked transaction, so every instance stamps from one clock and the per-site lock orders the stamps (SR-SRV-014, SR-SRV-013); an instance clock more than 30 s from the database's refuses to start and one more than 2 s off warns, which bounds the times that stay on the instance clock (SR-SRV-016); instances that cannot share a log (an unknown engine, or one older than 0.3.0) never run together, a site upgraded past an older instance is drained from it, and an old single-instance server is excluded (SR-SRV-017); live streams stay gap-free across instances (SR-SRV-015) | mitigated (plan 3c). Residual: a lock-holding instance that freezes or is partitioned holds a site's write lock only until the server ends its idle transaction (`idle_in_transaction_session_timeout` 10 s, `statement_timeout` 10 s) and the actor gives up on a write after 12 s; other instances see `503 busy` for at most that long. A database clock that steps back (failover to a slower clock) refuses writes with `time_went_backwards` until it catches up (fail-closed). |
| H8 | Lost or tampered audit events | SR-AUD-001, SR-AUD-002, SR-AUD-003, SR-AUD-004, SR-AUD-005, SR-AUD-006, SR-AUD-007, SR-AUD-008, SR-AUD-009. Residual risk: (1) no external anchor: a database superuser can rewrite the whole chain consistently, or truncate the tail together with the `sites` head, without detection (planned: head-hash anchoring / exported checkpoints, plans 3 and 5); (2) engine upgrades: a site is upgraded in the log by `EngineUpgraded` and older segments are replayed by segment (SR-ENG-011 to SR-ENG-013, H21); logs written by 0.1.0 are refused explicitly rather than diverging (ruling S23). | mitigated (plan 2), residual risk open (plans 3, 5) |
| H9 | Rules changed after the fact (pack files edited after publication) | `altered_pack_files_refused`, `publish_pack_idempotent_and_immutable` (permo-store), `pack_hash_mismatch_refused` (permo-events); unnumbered tests, see below | mitigated (plan 2) |
| H10 | Roles asserted by the caller instead of derived from grants | `roles_come_from_grants_not_caller` (permo-events); unnumbered test, see below | mitigated (plan 2) |
| H11 | Caller-supplied command time: one command far in the future would make every later command `TimeWentBackwards` and freeze the site | The service rejects a command time more than 5 minutes ahead of the server clock (`FutureTime`), without an event; backdating below the last command time is already rejected (`future_command_time_rejected` (permo-service), `command_time_cannot_go_backwards` (permo-events); unnumbered tests). Skew between server instances is covered by database time (H7, SR-SRV-014). | mitigated (plan 2) |
| H12 | Server process crash loses state (a panicking site actor drops or doubles commands) | SR-SRV-002; the restart reopens the site from the event log, and SR-SRV-001 shows a full server restart keeps a system suspension; SR-SRV-006: an ambiguous append (committed, but the connection was lost) reloads the site from the log instead of leaving it stale | mitigated (plan 3a) |
| H13 | Impersonation via request body (a client names another actor, roles or a time) or via a stale credential | SR-SRV-003, SR-SRV-004 | mitigated (plan 3a) |
| H14 | Silent missed live updates (a subscriber shows a stale, safe-looking picture) | SR-SRV-005; SR-SRV-001 shows a suspension reaching a live subscriber; SR-SRV-006: events recorded by an ambiguous append are published after the reload; a quarantined site ends open streams with an explicit `unavailable` event (`quarantine_ends_open_streams`) | mitigated (plan 3a) |
| H15 | The server is made unavailable, or cannot be stopped, by stalled or numerous clients | SR-SRV-008 (shutdown grace deadline; 10 s header-read timeout, `stalled_header_is_disconnected`); a server-wide concurrency limit (`max_concurrent_requests`, `timeouts_and_concurrency_limit`); live streams capped separately so they cannot starve commands (`max_streams`, SR-SRV-012 `sr_srv_012_streams_cannot_starve_commands`) | mitigated (plan 3a; stream cap plan 3b) |
| H16 | Secrets (the database password) printed in error messages or logs | SR-SRV-009; `ServerConfig`'s `Debug` redacts the database URL; API errors never carry store or SQL details | mitigated (plan 3a) |
| H17 | Signature repudiation or forged approval (an action recorded under an actor who did not knowingly take it: a stolen session token, a replayed or borrowed re-authentication, or a statement text changed after signing) | SR-SIG-001, SR-SIG-002; every permit transition, control confirmation, override and pack activation records the statement id, version and SHA-256 hash of the text the actor signed, checked against the active packs and on replay (`statement_mismatch_recorded`, `stale_reauthentication_recorded`, `signature_replays_exactly`, `signed_transition_records_statement_hash`, `transition_without_ticket_401_no_event`, `ticket_from_other_actor_401`, `non_member_valid_ticket_not_consumed`, `concurrent_double_consume_has_one_winner`); the hash recorded is the one of the text the client showed the signer, so an outdated text is recorded as `StatementMismatch` (ruling S20, `stale_statement_hash_recorded_as_mismatch`); every pack defines an `activate_packs` statement, so activation can always be signed (ruling S22, `pack_without_activate_statement_rejected`); two-party handover SR-PMT-008 | mitigated (plan 3b) |
| H18 | Emergency override abused or never ending (an override by the wrong person or beyond the pack's limits, neighbours left working next to the overridden work, or an override that outlives its duration, also across a restart) | SR-OVR-001, SR-OVR-002, SR-OVR-003; an override from Requested is not an approval: a permit suspended under it must be approved before it can be resumed (ruling S18, `override_from_requested_suspend_resume_requires_approval`); the overrides report lists every override, current and past, to site admins and area authorities (`override_over_http_and_report`) | mitigated (plan 3b) |
| H19 | Credential stuffing or password guessing against login and re-authentication | SR-SRV-011 (`throttle_by_ip_across_usernames`, `throttled_before_hashing`, `throttle_uses_the_connection_peer_address`, `concurrent_guesses_are_bounded`); re-authentication is throttled per account apart from logins, so anonymous failures cannot block stop-work or override signing (ruling S19, `reauth_failures_throttled_per_account`, `anonymous_lockout_does_not_block_reauth`) | mitigated (plan 3b) |
| H20 | UI shows stale state as safe (the web UI keeps showing verdicts, often green, after its live feed silently stalled, dropped or skipped events) | SR-WEB-001; events only invalidate queries and the UI re-fetches the server's views, never computing verdicts itself; a `revoked` frame or a stream `404` leaves the site and drops its cached data (`revoked_frame_leaves_site`) | mitigated (web UI plan) |
| H21 | An engine upgrade changes a decision silently (a newer engine judges a permit or a request differently from the one that approved it, and nobody notices) | SR-ENG-011, SR-ENG-012, SR-ENG-013; the first open under a newer engine records `EngineUpgraded` and re-checks every live permit (an unsafe one is suspended and the change is in the log, `sr_eng_012_upgrade_event_rechecks_live_permits_and_replays`, `breaking_upgrade_suspends_refused_permit`); older segments are re-executed (exact) or applied from recorded `effects` with consistency checks (breaking); `permo events verify --site S --recheck` lists every older event the running engine would decide differently, as information (`recheck_reports_changed_decisions_without_failing`, permo-cli variant build). Residuals: (1) in a breaking upgrade's older segment, a forgery that is re-hashed throughout and internally consistent is detected only by `--recheck`, as information; it is within H8's missing external anchor. An effect-less prefix (for example 0.2.0 events, which record no `effects`) before a breaking engine's starting checkpoint is checked by the hash chain alone, and `--recheck` cannot check it either (there is nothing to apply and the breaking engine cannot re-execute it). The starting checkpoint under a breaking engine is only checked for well-formedness (it decodes, loads, every pack pin resolves, `check_state` holds); it is not re-proven by re-execution, so a checkpoint forged with a full re-hash after it is not detected at all; (2) recorded apply depends on the current hazard geometry: a geometry-changing engine must treat the recorded reach as authoritative and re-derive activities at its upgrade; (3) `pack_history` in a checkpoint is not bounded against the log (a re-hash forger can drop old pins or add a genuine pack that was never activated), within residual (1); (4) every historical pack version must stay resolvable, because loading a checkpoint needs every pin in its `pack_history`; (5) an instance between its open and a successful upgrade, and a fenced instance, serve reads from the old engine's state (stale reads; writes are refused); (6) draining assumes that a newer engine's `EngineUpgraded` still decodes under this schema; (7) the peer-rule tests tell the new rule from the old only in the variant build (the default build knows no version between 0.3.0 and 0.4.0 or after itself), so CI must run `scripts/check.sh`, not a bare `cargo test`; (8) the live effects guard (the recorded `effects` alone must rebuild the state a command produced) never refuses a risk-reducing command: suspend, reject, cancel, complete, close, close area, revoke role and ticks are recorded even when it objects, and the objection is logged at error level by site and sequence (`guard_objection_never_refuses_stop_work` (permo-service), `suspend_recorded_despite_guard`, `reject_recorded_despite_guard`, `cancel_recorded_despite_guard`, `complete_recorded_despite_guard`, `close_recorded_despite_guard`, `close_area_recorded_despite_guard`, `revoke_role_recorded_despite_guard`, `tick_expiry_recorded_despite_guard`, `risk_increasing_commands_refused_when_guard_objects` (permo-events)); such a recorded event may make a future breaking open of that site fail closed (its effects cannot be applied) until the log is repaired, which is the accepted cost of never blocking a stop-work; reporting a lost isolation is risk-reducing too (`sr_iso_005_report_lost_is_risk_reducing`), every other isolation command is refused when the guard objects (`isolation_commands_refused_when_guard_objects`). Engine 0.4.0 (isolations) adds commands, events and effect/checkpoint fields (systems, certificates, a permit's systems, an activity's live systems, the certificates a closing permit leaves), all omitted when empty, which they always are in a 0.3.0 segment: 0.3.0 stays `Exact` and its golden log re-executes byte for byte under 0.4.0 (`zero_three_log_replays_exactly_under_0_4_0`); recorded certificate and system changes are checked against their command on recorded apply (`tampered_certificate_effects_rejected`); the golden 0.4.0 log is pinned (`isolation_events_replay_exactly`) and replays exactly under the test variant 0.4.1-test (`zero_four_log_replays_exactly_under_variant`). Residual (9): pack 0.3.0's `IsolationRequired` at Request is enforced by engine 0.4.0 only; a 0.3.0-engine segment that requested an electrical or gas-line permit without systems under pack 0.3.0 (which ships with 0.4.0, so only by publishing it to an older server) would diverge on exact replay and the site would fail closed until repaired | mitigated (engine upgrade plan), residuals open |
| H22 | Work on equipment not isolated (a permit is issued, resumed or overridden into work on a system that is still live because its isolation was never applied, not verified, or not joined) | SR-ISO-001 (`sr_iso_001_issue_refused_without_verified_isolation`, `sr_iso_001_resume_refused_without_verified_isolation`, `override_refused_without_isolation`), SR-ISO-006 (`sr_iso_006_request_refused_without_isolated_system`), SR-ISO-007 (`sr_iso_007_isolation_lifecycle_over_http`, `permit_view_shows_coverage`), SR-ISO-008 (`sr_iso_008_issue_blocked_shows_missing_isolation`); the emergency override never skips the isolation gate (owner decision 2026-12-02); end to end, Issue goes through only once the holder joins the verified isolation (`isolation_lockout_join_issue_and_report_lost`, web e2e). Whether a permit's type requires isolation is recorded on the permit when it is created, from the pack version it is created under, and cross-checked on recorded apply and checkpoint load; a later pack activation neither adds nor drops the `Request` check (ruling R15, `sr_iso_006_request_refused_after_pack_bump`, `sr_iso_006_isolation_required_recorded_at_creation`). Replay pins the gate: an Active or ActiveOverridden permit that fails it is refused on recorded apply (SR-ISO-011, `sr_iso_011_gate_invariants_pin_recorded_logs`). Residuals: shared isolation residuals (a), (b), (c) (see Residual risks (isolations)); and (d) a permit created before a pack requiring isolation for its type was activated carries on without naming systems (in flight, `in_flight_permit_unaffected_by_isolation_required`): the Issue gate still binds every system it does name, but such a permit names none. Only permits created before that first activation are affected; a later pack bump does not reopen the gap. | mitigated (isolations plan), residuals open |
| H23 | Re-energising under live work (an isolation is removed, so its system may return to service, while work that relies on it is still under way) | SR-ISO-004 (`sr_iso_004_remove_refused_while_joined`, `expired_permit_keeps_isolation`, `close_leaves_certificates`): a certificate cannot be removed while any permit is joined, an Expired permit keeps its isolations until it is closed, and only Closed, Cancelled or Rejected release them; a permit cannot leave its isolation while its work is under way (`leave_refused_while_active`); a system held by a certificate cannot be redefined or retired (`SystemHeld`). Residuals: (b) a system re-energised physically without removing the certificate is not seen by Permo; after the last permit leaves, removal is one signed step by an isolation authority, who confirms in the statement that everyone has left and the work is clear. Shared isolation residuals (a), (b), (c) also apply (see Residual risks (isolations)). | mitigated (isolations plan), residuals open |
| H24 | Live work on a locked-out system (work that needs a system running, for example testing or commissioning, goes ahead while an isolation holds it, so the crews of both jobs assume opposite plant states) | SR-ISO-003 (`sr_iso_003_live_need_red_while_held`, `held_from_first_lock`, `live_need_green_when_not_held`, `advisory_check_unaffected`): live-need work is Red from the first locked point, through Applied and Verified and while Lost; an Active live-need permit is suspended when a lock is applied (`live_permit_suspended_when_lock_applied`); the emergency override never covers live work on a locked-out system (ruling R14, SR-ISO-009): it is refused (`SystemLockedOut`) and not offered (`sr_iso_009_override_refused_for_locked_out_live_work`), and an overridden permit needing live a system that becomes held is suspended by the system (`sr_iso_009_lock_suspends_overridden_live_work`, recorded and replayed in `sr_iso_009_lockout_suspends_override_and_replays`); replay refuses an Active or ActiveOverridden permit needing live a held system (`sr_iso_011_gate_invariants_pin_recorded_logs`); the map and check here mark the spaces a held system serves as locked out (padlock and grey hatch, never a verdict colour; `isolation_lockout_join_issue_and_report_lost`, web e2e). Residuals: (e) the recorded lockout reason names the system by id (`system-locked-out:<system>:<certificates>`; the 0.4.0 golden log is pinned), and only the display layer shows the system's name (ruling R12, `locked_out_reason_names_the_system`): raw event and live-feed consumers see ids; (f) advisory checks and the verdict map name no systems, so their verdicts carry no lockout reason: "check here" and the map list the locked-out systems of a space beside the verdict instead. (j) an emergency live test under a lockout cannot be overridden: the isolation must be removed first (all permits joined to it leave, then an isolation authority removes it). Shared isolation residuals (a), (b), (c) also apply (see Residual risks (isolations)). | mitigated (isolations plan), residuals open |
| H25 | A lost isolation not acted on (a lock found missing or a valve found open is noticed, but the work relying on it carries on) | SR-ISO-002 (`sr_iso_002_lost_isolation_suspends_joined`, `resume_refused_while_joined_to_lost`): the report suspends every joined Active permit by the system, and Resume is refused until the permit leaves the lost certificate and joins a fresh verified one; SR-ISO-005 (`sr_iso_005_report_lost_never_refused`, `sr_iso_005_report_lost_on_certificate_holding_nothing_is_a_no_op`, `sr_iso_005_report_lost_is_risk_reducing`): anyone with a role at the site may report, the report is never refused for a known certificate and the effects guard never blocks it; SR-ISO-007 over HTTP; reachable in two steps from the certificate and from "check here" on a phone (`isolation_lockout_join_issue_and_report_lost`, web e2e). Residuals: (g) the report is never refused, but it must be signed like every isolation command (ruling R9, `isolation_commands_need_signatures`): the reporter re-enters their password, so a person who cannot re-authenticate (forgotten password, throttled re-authentication, H19) cannot record it and must stop the work by other means and tell an isolation authority; (h) only joined permits are suspended: work on the system that never named it (residual (c)) carries on; (i) Permo cannot notice a loss itself (residual (b)): it acts only once someone reports it. (k) activating packs that drop the isolation statements is refused while any certificate is not Removed, so a loss report, a leave and a removal stay signable (ruling R16, SR-ISO-010, `sr_iso_010_activation_keeps_isolation_statements`, `sr_iso_010_activation_refused_without_isolation_statements`): an admin who wants an isolation-less pack must first remove every certificate; (l) "check here" cannot offer the report when the isolations read fails with no cached data: it shows the error and a retry instead of a lockout list (and a failed refetch over old data is shown above whatever the old data says, `check_here_shows_a_failed_refetch_when_old_data_shows_nothing_locked_out`); the certificate card on the Isolations screen is another route. Shared isolation residuals (a), (b), (c) also apply (see Residual risks (isolations)). | mitigated (isolations plan), residuals open |

## Residual risks (isolations)

Shared by H22–H25 (cited there as shared isolation residuals):

- (a) No partial isolation: a certificate covers whole systems and is Verified only with
  every point locked, so work on part of a system needs the whole system isolated
  (stricter, not weaker), and Permo has no notion of a section of a system or a point that
  isolates only part of one.
- (b) No physical-lock integration: Permo records signed statements that a point was
  locked, tested and verified; it does not see the padlock, breaker or valve, so a lock
  removed or a valve opened in the field stays Verified in the record until someone reports
  it lost.
- (c) Permits name their systems by hand: a requester who leaves out a system, or names it
  Live instead of Isolated, is not caught by the gate (the systems serving the permit's
  spaces are only suggested on the form, and the area authority's approval is the check).

## Residual risks (server)

- Several instances may serve one database (plan 3c, see docs/operations.md); there is no
  automatic failover or routing, and upgrades are rolling from 0.3.0 on (older instances drain, see
  docs/operations.md; peers older than 0.3.0 or unknown are refused, SR-SRV-017).
- ~~Revoking a role does not end a live stream that is already open.~~ Mitigated (plan 3b,
  SR-SRV-010): revoking the subscriber's last role at the site closes the stream with an
  explicit `revoked` event.
- ~~Open live streams outlive a role revocation, an account disable and a person's
  erasure.~~ Mitigated (plan 3b, SR-SRV-010): the stream's token is re-authenticated every
  `stream_reauth_interval` (`PERMO_STREAM_REAUTH_SECS`, default 15 s), so a disabled
  account, a revoked token or an erased person closes the stream (`revoked`) within one
  interval, and a failed check closes it (`unavailable`, `auth_check_failed`); events
  recorded during that interval may still be delivered.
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
  (`max_body_bytes`, default 1 MiB); the only per-field cap is the override reason (1-500
  characters).
- Live streams cannot starve commands and reads: they have their own server-wide cap
  (`max_streams`, below `max_concurrent_requests`; SR-SRV-012). There is no per-principal
  stream cap, so one member can still take every stream slot and lock other members out of
  live feeds (`503 too_many_streams`); per-principal caps are plan 3c.
- An open stream keeps its plaintext bearer token in memory for the stream's lifetime (it is
  needed for the periodic re-authentication).
- Loss of the advisory lock's database session is not detected: if the connection holding
  the lock drops, the lock is released while the server keeps running, and a second
  instance could then start and run actors for the same sites (appends stay serialised by
  the per-site sequence check, so the log is not forked, but the two instances contend).

## Residual risks (safety workflow)

- Username lockout (accepted, ruling S12): anyone can send five wrong passwords for a
  victim's username and keep that account locked out of login for as long as they repeat
  it, from any number of addresses. It no longer blocks the victim's signing tickets
  (ruling S19): a person already signed in can still re-authenticate to stop work, suspend
  or override.
- Re-authentication guesses (accepted, ruling S19): the holder of a stolen token gets 5
  password guesses per 15 minutes per account at `POST /api/auth/signing-ticket`, counted
  apart from logins and not per address.
- A signing ticket is not bound to an action: within its 120 s it signs any one signable
  action of its actor (at any site where the actor is a member). The signature still names
  the statement shown for the action actually taken (ruling S20).
- A signing ticket is consumed before the command runs: if the command then cannot be
  recorded (`503 busy`, a timeout), the ticket is burned without an event and the person
  must re-authenticate.
- Statements are looked up per action across all active packs, not per pack (ruling S21):
  independently written packs must define identical text for every statement they share.
  Every pack now defines an `activate_packs` statement (ruling S22), so any two packs
  activated together must agree on that text, and packs with permit types on their
  transition statements; combinations from different authors are refused at activation
  until a per-pack statement lookup exists (later plan).
- A handover offer has no expiry of its own: it stays pending until accepted or withdrawn,
  or until the permit leaves Active/Suspended (completion, expiry, an override clear it).
- Login-activity oracle (accepted, ruling S12): a `429` reveals that someone failed to log in
  recently with that username (the answer is identical for unknown usernames, but a blocked
  username shows recent failed attempts).
- Behind a reverse proxy every client shares the proxy's address and so one IP bucket; no
  proxy header is trusted.
- Database pool starvation under a login flood on one username: concurrent attempts for one
  key queue on its advisory lock, each holding a pooled connection while it waits; the
  number of such waiters is bounded only by `max_concurrent_requests`.
- `login_attempts` rows are purged only when their username or IP bucket is seen again, so
  rows of keys never seen again remain; `signing_tickets` rows (used and expired) are never
  purged. Neither holds a password or a usable ticket.
- An overridden permit is not suspended by a new Red before its override expires, e.g. an
  evacuation closure over its area: by design (spec 15.9), the override authority accepted
  the risk, bounded by the override's duration (at most `max_override_minutes`, 120 in the
  facility pack). Neighbours of the overridden work are still suspended.
- An override's end is applied by the tick, so a permit can still read `active_overridden`
  for up to one tick interval after its `expires_at` (its neighbours stay blocked meanwhile,
  which is the safe side).
- An override from Requested (ruling S9) starts work that never went through the approval
  chain; it is signed, recorded with reason and category, and listed in the overrides report.
  It is not an approval (ruling S18): once suspended, such a permit must be approved before
  it can be resumed.
- A permit whose window ends while it is overridden becomes Expired and keeps blocking its
  area until an area authority closes it (ruling S13;
  `override_window_end_expires_and_keeps_blocking`).

## Personal data in events

Events reference actors only by opaque registered id (SR-AUD-004, SR-AUD-009). The free-text
fields `label` (area closure), the suspend `reason` and the override `reason` (in
`PermitOverridden` events and the overrides report) are recorded verbatim and cannot be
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
| H8, H21 | A log is replayed by the engine that wrote it or by a newer one that knows it: an older exact engine is re-executed, an older breaking one applied from its recorded effects and checkpoints; a log naming an engine this build does not know (corrupt, unparseable, older than the history, or newer than the build) is refused and never replayed on a guess. A zero-two (0.2.0) log replays exactly under 0.3.0 and 0.4.0; a zero-three (0.3.0) log replays exactly under 0.4.0. | `sr_eng_013_unknown_or_newer_engine_refused`, `sr_eng_011_zero_two_log_replays_exactly_under_zero_three`, `zero_three_log_replays_exactly_under_0_4_0` (permo-events) |
| H17 | A handover offer moves nothing until the recipient accepts: only the holder may offer or withdraw, an offer to oneself or a second pending offer is refused, and a pending offer is cleared when the permit completes or expires. | `non_holder_cannot_offer`, `self_offer_rejected`, `double_offer_rejected`, `withdraw_clears_offer`, `offer_cleared_on_complete_and_expiry` (permits), `handover_over_http_two_parties` (permo-server) |
| H17 | Every permit type's signable actions need a statement in the pack, every pack an `activate_packs` statement (S22), shared statements must not differ across packs, and statement hashes are fixed SHA-256 of the text. | `statements_required_for_signable_actions`, `pack_without_activate_statement_rejected`, `differing_shared_statements_rejected`, `statement_hash_known_vector` (pack) |
| H17 | The recorded scenario runner (`permo scenario run --database-url`) signs without re-authentication; its help warns that its signatures are fabricated and for testing only. | `scenario_run_help_warns_of_fabricated_signatures` (permo-cli) |
| H18 | An override returns to its origin gate on expiry from every origin (Requested, Approved, Suspended); a permit whose window ends while overridden becomes Expired and keeps blocking until closed (S13); an override needs the pack's rules and role; an override from Requested inserts its activity; overrides replay exactly. | `override_expiry_returns_to_origin_gate`, `override_window_end_expires_and_keeps_blocking`, `override_from_requested_inserts_activity` (permits), `override_needs_pack_rules`, `override_suspends_neighbour_with_ended_window` (runtime), `override_replays_exactly` (permo-events) |
| H18 | A pack role `override-authority` requires override rules (and vice versa); several packs' rules merge to the minimum duration and the union of categories. | `override_role_requires_rules`, `override_rules_merge_minimum_and_union` (pack) |
