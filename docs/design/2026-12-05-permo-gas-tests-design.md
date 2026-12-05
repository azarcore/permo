# Permo gas tests — design

Date: 2026-12-05. Status: draft for owner approval.
Parent: `2026-11-22-permo-platform-design.md` (§9 WIP list item 2, §7.3 freshness, §15.1 hazards, §15.2 controls, §15.4 re-checks). Follows `2026-12-02-permo-isolations-design.md` in structure and rules.

## 1. Intent

Before anyone enters or works in a space where the air may be dangerous, a gas tester measures it. Permo today records only that someone signed a `gas-test` control, which lasts 120 minutes. It stores no readings, so it cannot tell a pass from a fail, and a fail found by one crew does nothing to the crew next door.

This module records real readings and makes them drive decisions. The failures it must prevent:

1. **Work started on paperwork alone.** A permit that needs a gas test can't be issued or resumed without a recent, passing, recorded test that covers where the work is.
2. **A known bad reading that blocks only one permit.** The owner decided (2026-12-05) that a failing reading **marks the area unsafe**: it becomes a hazard over the tested space, so every piece of work sensitive to that gas turns Red there and nearby, including active work, which is suspended.
3. **A bad atmosphere forgotten.** A fail never clears with time. Only a later passing test of the same space clears it.
4. **An override around the air.** The owner decided (2026-12-05) that an emergency override never covers gas, as for isolations: it can't start work without the passing test Issue would need, and a fail suspends overridden work too.

## 2. Goals, non-goals, anti-goals

**Goals**
- Packs define the **gases** measured, their pass limits, units and the hazard tag a failure on each side raises.
- Pack permit types can **require a gas test** (owner decision 2026-12-05). In `facility-maintenance`, confined-space entry always needs one.
- A gas tester records a signed **gas test** for one space: a reading for each gas, the instrument used, and the time.
- **Pass:** every gas the pack defines has a reading within its limits. A pass satisfies evidence-linked `gas-test` controls for permits working in that space until it expires.
- **Fail:** any reading outside its limits. The space gets an **atmosphere hazard** carrying the tags of the gases that failed. Sensitive work is Red through the normal conflict path, and the existing re-check suspends Active permits and blocks Approved ones.
- **Report gas:** anyone with a site role can mark a space as having a bad atmosphere without readings (someone smells gas, or a personal monitor alarms). It acts like a fail.
- The web app records tests, shows each space's latest test and atmosphere state, marks failed spaces on the map, and puts "Report gas" on the phone "check here" screen.
- Safety records: new hazards, `SR-GAS-*` requirements with tests, operations doc.

**Non-goals (later)**
- Live sensor feeds and fixed detectors (the platform's "later live sensor feeds").
- Instrument calibration and bump-test records. The instrument is a free-text id on each test.
- Different gas sets per permit type or per space. Every test measures every gas the pack defines.
- Retesting on a schedule *during* work beyond the existing expiry (the expiry already suspends active work).
- Gas dispersion modelling. Hazard reach is the pack's metric reach, as for every hazard.

**Anti-goals** (failure even if it "works")
- A permit issued or resumed with no passing, unexpired test covering every space its work volume touches, when its controls require a gas test.
- A failing reading that leaves sensitive work nearby Green, including work running under an override.
- An override granted to a permit whose gas test is missing, expired or incomplete, or whose work is Red because of a bad atmosphere.
- An atmosphere hazard cleared by anything other than a complete passing test of that space (not by expiry, not by an incomplete test, not by deleting anything).
- A fail, or a gas report, refused for any reason other than malformed input or an unknown space.
- A missing reading counted as a pass.

## 3. Constraints

- Pure Rust. New module crate `modules/permo-mod-gas-tests`, following `permo-mod-isolations`.
- Every state change is a signed command and an event in the hash-chained log, with recorded effects.
- The engine moves to **0.5.0**. New commands don't change how existing events replay, so 0.3.0 and 0.4.0 segments stay `Exact` in `ENGINE_HISTORY`.
- Pack schema changes are backward compatible. Old packs (no gases) stay valid and behave as today: a `gas-test` control stays signature-confirmed.
- Recording a fail and reporting gas are risk-reducing: never refused by the effects guard (engine-upgrade ruling), the same as `ReportIsolationLost`.
- Readings are stored as exact decimals in the log (no floats, NaN or infinities). A negative reading is malformed.
- Multi-instance rules hold unchanged.

## 4. Approaches considered

| | Approach | Trade-off |
|---|---|---|
| **A — chosen** | Gas tests as their own records. A fail creates a hazard activity over the space, tagged per failed gas. A pass satisfies evidence-linked controls by space | Only the endangered work turns Red; reuses the hazard machinery and works across packs. Most work: module, events, engine bump, pack, web |
| B | A fail closes the area (`area-closed`) | Cheap, but blocks all work, including the repair crew and the retest, and loses which gas failed |
| C | Readings on the permit's control, with a separate "gas alarm" command | Less structure, but tests aren't shared between permits, and pass and fail live apart |

The owner picked A (2026-12-05).

## 5. Model

### 5.1 Gases (pack)

```
Gas { id, name, unit,
      low:  Option<Limit { value: Decimal, inclusive: bool, raises: HazardTag }>,
      high: Option<Limit { value: Decimal, inclusive: bool, raises: HazardTag }> }
```

`facility-maintenance` 0.4.0 defines the usual four-gas set. *Designer's call:* these are common UK alarm levels. A site's competent person should confirm them, and they are pack data, so they can be changed without a code change.

| id | name | unit | pass when | too low raises | too high raises |
|---|---|---|---|---|---|
| `o2` | Oxygen | % vol | 19.5 ≤ x ≤ 23.5 | `oxygen-deficiency` | `oxygen-enrichment` |
| `lel` | Flammable gas | % LEL | x < 10 | — | `flammable-atmosphere` |
| `h2s` | Hydrogen sulphide | ppm | x < 5 | — | `toxic-atmosphere` |
| `co` | Carbon monoxide | ppm | x < 20 | — | `toxic-atmosphere` |

*Designer's call (builder check):* each limit carries its own `inclusive` flag and its own tag, so oxygen enrichment (a fire risk) is not reported as deficiency. `oxygen-enrichment` is added to the shared hazard vocabulary. Pack validation requires at least one limit per gas, every tag to be in the vocabulary, and unique ids.

The pack also sets `gas_test.valid_for_minutes` (120, matching today's control).

### 5.2 Gas tests

```
GasTest { id, space: SpaceId, readings: { GasId -> Decimal }, instrument: String,
          tested_by: ActorId, tested_at: Timestamp, pack: PackRef,
          outcome: Pass | Fail { failed: [GasId] } | Incomplete { missing: [GasId] },
          valid_until: Option<Timestamp> }   // Pass only
GasReport { id, space, gases: [GasId], note, reported_by, reported_at }
```

| Command | Who signs | Effect |
|---|---|---|
| `RecordGasTest { test, space, readings, instrument }` | `gas-tester` | `tested_at` is the server time of recording. Outcome worked out against the active pack's limits *at recording time* and stored in the event. Unknown gas ids are malformed; a missing gas makes it Incomplete (or Fail, if another reading failed) |
| `ReportGas { report, space, gases, note }` | any actor with a site role | At least one gas. Any space, including a level or the site. Never refused except for malformed input or an unknown space |

- *Designer's call (builder check):* the tester can't enter a time. Readings are recorded when taken or soon after, and a client-supplied time would let a backdated pass clear a newer fail. "Newest" always means log order.
- *Designer's call (builder check):* a report on a level or the site marks **every leaf space beneath it** Unsafe. Each leaf is then cleared by its own passing test. Someone smelling gas on a floor needn't know the room.
- **A leaf space's atmosphere state** comes from its history, newest first:
  - **Fail or ReportGas** → the space is **Unsafe**, with the tags of the failed or reported gases. A later fail or report adds its tags; the set only grows until it is cleared.
  - **Pass** → clears everything: the space is **Clear**, and the test counts as evidence until `valid_until`.
  - **Incomplete with no failure** → changes nothing. It can't clear Unsafe and isn't evidence.
- *Designer's call:* a pass clears *all* tags, because a complete pass measured every gas.
- *Designer's call:* tests are for leaf spaces (rooms, not levels or the site). A level-wide test would hide which room had the reading.
- An Unsafe space is an **atmosphere activity** over the space's geometry, creating its tags, with no work type (like area closures, platform §15.1). Hazard reach comes from the pack. `oxygen-deficiency` gets reach `{}` (the space only).
- Expiry of a pass changes no hazard. It only stops counting as evidence.

### 5.3 Permits and controls

- Control kinds gain an optional `evidence = "gas-test"` in the pack. For such a kind:
  - `ConfirmControl` is refused (`EvidenceLinked`).
  - The control is **satisfied** at time *t* when every leaf space the permit's work volume overlaps has a Clear atmosphere state and a Pass with `valid_until > t`.
  - The control's `valid_until` is the earliest `valid_until` among those passes. The existing tick then suspends an Active permit when it runs out, unchanged.
- `facility-maintenance` 0.4.0 marks `gas-test` with `evidence = "gas-test"`.
- *Designer's call:* which rules apply follows how controls resolve today, against the active pack. Permits whose `gas-test` control was signature-confirmed under 0.3.0 keep that confirmation until it expires. After that only test evidence counts.
- **Required tests (owner decision 2026-12-05):** pack permit types gain `gas_test = "required" | "none"` (default "none"). It is read from the pack version the permit is created under and recorded on the permit at creation (as R15 did for isolation). A required permit carries an evidence-linked `gas-test` control from creation, beside any the matrix adds.
- The issue/resume gate handles controls as today.
- **Emergency override never covers gas (owner decision 2026-12-05),** mirroring R14 for isolations:
  - The override command is refused unless every evidence-linked control is satisfied, the same check as Issue. An override still covers other unconfirmed controls.
  - A Red caused by an atmosphere activity carries its own reason code (for example `AtmosphereUnsafe`, beside `SystemLockedOut`). An override is refused while the permit's decision contains it.
  - The re-check suspends an ActiveOverridden permit when its decision gains that reason, as it does for `SystemLockedOut`. When an evidence-linked control expires, the tick suspends ActiveOverridden permits as well as Active ones.

### 5.4 Conflicts and re-checks

- No new constraint: the atmosphere activity takes part through hazard tags, so `mod-conflicts` produces the Red with a reason. *Designer's call:* the reason names the space and the test or report, for example "Flammable gas 14 % LEL in L2 plant room (test GT-3)".
- *Designer's call (builder check):* everyone in a room breathes its air, so every work type in `facility-maintenance` is sensitive to `toxic-atmosphere` and `oxygen-deficiency`. Hot work and electrical work are also sensitive to `oxygen-enrichment`. This is pack data, not an engine rule like `area-closed`.
- Re-check triggers (§15.4) gain: a space becoming Unsafe or gaining tags; a space cleared.
- Recording a pass can't make anything less safe, so it never suspends anything.

## 6. Pack and site changes

- `facility-maintenance` 0.4.0:
  - the gases above, and `gas_test.valid_for_minutes = 120`;
  - `gas-test` control: `evidence = "gas-test"`;
  - hazards `oxygen-deficiency` and `oxygen-enrichment` (reach `{}`, forbidden);
  - the sensitivities in §5.4;
  - `gas_test = "required"` on `confined-space-entry`;
  - statements `record_gas_test` and `report_gas`.
- Pack schema: `[[gas]]`, `[gas_test]`, control `evidence`, permit type `gas_test`. Validation rejects unknown evidence kinds and an evidence-linked control in a pack with no gases. Activating a pack that drops the gases while any space is Unsafe is refused, as R16 did for isolations.
- Demo seed: one passing test in the plant room that the gas-line permit's control relies on, and one failed test (high LEL) in another room, so the map shows a red atmosphere with hot work blocked.
- Scenarios: one per anti-goal, plus "fail suspends active hot work nearby, gas-line repair continues".

## 7. Web app

- **Gas tests screen** (new sidebar entry): each space's atmosphere state (Clear until a time, Unsafe with which gases, Never tested), and the history of tests and reports. "Record test" opens a form with one field per pack gas showing its unit and limits. Fields outside the limits are flagged as you type. The form is signed through the existing signing dialog.
- **Permit detail:** for an evidence-linked control, which spaces are covered and until when, and which are missing.
- **Map (2D and 3D):** Unsafe spaces get an atmosphere marking (a symbol plus a pattern, not a verdict colour), as locked-out spaces do. Verdict colours for the selected work type already show the effect.
- **Check here (phone):** the chosen space's latest test and state, and **Report gas**, reachable in as few steps as Report lost isolation.

## 8. Safety records

- Hazards: H26 work started without a valid gas test, including under an override; H27 a known bad atmosphere not acted on beyond one permit, including overridden work; H28 a bad atmosphere cleared without a passing test; H29 a stale or incomplete test treated as a pass.
- Requirements `SR-GAS-001…`, each traced to tests.
- `docs/operations.md`: recording tests, gas reports, clearing an Unsafe space.

## 9. Owner decisions

1. **A failing reading marks the area unsafe** (2026-12-05), not only the permit it was taken for.
2. **Approach A** (2026-12-05).
3. **An emergency override never covers gas** (2026-12-05): no override without the passing test Issue needs, and a bad atmosphere suspends overridden work.
4. **Permit types can require a gas test** (2026-12-05); confined-space entry always does.

## 10. Left to the builder

- Exact crate APIs, event and DTO names, error codes, HTTP routes.
- The decimal representation in events, within §3.
- Where the atmosphere activity and evidence check plug in, following `permo-mod-isolations` and `permo-mod-zones` closures.
- Web component structure, within the existing shadcn style and blueprint map.
