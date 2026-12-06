#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

//! The gas test API over a real server (gas tests design §5.1–§5.4):
//! recording tests and reports, what the gas view and the permit view say,
//! and the refusals.

mod common;

use common::{Server, World, at, boxed, window};
use reqwest::StatusCode;
use serde_json::{Value, json};
use sqlx::postgres::{PgConnectOptions, PgPoolOptions};

const SITE: &str = "/api/sites/demo";
const NAMES: &[&str] = &[
    "root", "alice", "bob", "ivan", "gus", "oscar", "ian", "mallory",
];

fn grants() -> [(&'static str, &'static str); 6] {
    [
        ("alice", "requester"),
        ("bob", "area-authority"),
        ("ivan", "issuer"),
        ("gus", "gas-tester"),
        ("oscar", "override-authority"),
        ("ian", "isolation-authority"),
    ]
}

/// The L2 plant room (a leaf space).
fn plant_room() -> Value {
    boxed([0.0, 0.0, 4.0], [10.0, 10.0, 8.0])
}

/// Hot work at x 20..21, inside the L2 office, 10 m from the plant room.
fn office_corner() -> Value {
    boxed([20.0, 0.0, 4.0], [21.0, 10.0, 8.0])
}

fn pass() -> Value {
    json!({"o2": "20.9", "lel": "0", "h2s": "0", "co": "0"})
}

/// A signed POST that must be recorded with outcome `ok`; returns its event.
async fn ok(w: &World, server: &Server, who: &str, path: &str, body: Value) -> Value {
    let (status, resp) = w.client.post_signed(server, who, path, &body).await;
    assert_eq!(status, StatusCode::CREATED, "{path}: {resp}");
    assert_eq!(
        resp["event"]["outcome"],
        json!({"result": "ok"}),
        "{path}: {resp}"
    );
    resp["event"].clone()
}

async fn gas_test(w: &World, server: &Server, space: &str, readings: Value) -> Value {
    ok(
        w,
        server,
        "gus",
        &format!("{SITE}/gas-tests"),
        json!({"space": space, "readings": readings, "instrument": "PID-7"}),
    )
    .await
}

async fn transition(w: &World, server: &Server, who: &str, permit: &str, name: &str) -> Value {
    let (status, resp) = w
        .client
        .post_signed(
            server,
            who,
            &format!("{SITE}/permits/{permit}/transitions"),
            &json!({"transition": {"name": name}}),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{resp}");
    resp["event"]["outcome"].clone()
}

async fn get(w: &World, server: &Server, who: &str, path: &str) -> Value {
    let (status, body) = w.client.get(server, who, path).await;
    assert_eq!(status, StatusCode::OK, "{path}: {body}");
    body
}

async fn create_permit(
    w: &World,
    server: &Server,
    id: &str,
    permit_type: &str,
    volume: Value,
    systems: Value,
) {
    let (status, resp) = w
        .client
        .post(
            server,
            "alice",
            &format!("{SITE}/permits"),
            &json!({
                "permit": id,
                "permit_type": format!("facility-maintenance/{permit_type}"),
                "holder": w.actors["alice"],
                "volume": volume,
                "window": window(8, 16),
                "systems": systems,
            }),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{resp}");
    assert_eq!(resp["event"]["outcome"], json!({"result": "ok"}), "{resp}");
}

/// Permit `id` created, requested and (if `approve`) approved.
async fn requested(w: &World, server: &Server, id: &str, permit_type: &str, volume: Value) {
    create_permit(w, server, id, permit_type, volume, json!([])).await;
    assert_eq!(
        transition(w, server, "alice", id, "request").await,
        json!({"result": "state", "state": "requested"})
    );
}

async fn approved(w: &World, server: &Server, id: &str, permit_type: &str, volume: Value) {
    requested(w, server, id, permit_type, volume).await;
    assert_eq!(
        transition(w, server, "bob", id, "approve").await,
        json!({"result": "state", "state": "approved"})
    );
}

fn space<'a>(view: &'a Value, id: &str) -> &'a Value {
    view["spaces"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["space"] == id)
        .unwrap_or_else(|| panic!("no space {id} in {view}"))
}

/// A confined-space entry is refused at Issue without a passing test; a
/// pass is recorded, the entry issues; a failing test nearby suspends hot
/// work, and a pass clears it, over HTTP, and the live feed carries the
/// gas events.
#[sqlx::test(migrations = "../permo-store/migrations")]
async fn sr_gas_011_gas_lifecycle_over_http(_pool: PgPoolOptions, opts: PgConnectOptions) {
    let w = World::new(&opts, NAMES).await;
    let server = w.start().await;
    w.trained_demo_site(&server, &grants()).await;
    let mut feed = w
        .client
        .stream(&server, "bob", "/api/sites/demo/stream")
        .await;

    // An outsider cannot tell the site exists.
    let (status, body) = w
        .client
        .get(&server, "mallory", &format!("{SITE}/gas"))
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{body}");
    assert_eq!(body["error"], "not_found");

    let view = get(&w, &server, "alice", &format!("{SITE}/gas")).await;
    let ids: Vec<&str> = view["gases"]
        .as_array()
        .unwrap()
        .iter()
        .map(|g| g["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, ["o2", "lel", "h2s", "co"], "{view}");
    assert_eq!(
        view["gases"][0],
        json!({
            "id": "o2", "name": "Oxygen", "unit": "% vol",
            "low": {"value": "19.5", "inclusive": true},
            "high": {"value": "23.5", "inclusive": true},
        })
    );
    assert_eq!(
        view["gases"][1]["high"],
        json!({"value": "10", "inclusive": false})
    );
    assert_eq!(view["gases"][1]["low"], Value::Null);
    assert!(view["spaces"].as_array().unwrap().len() >= 4, "{view}");
    for s in view["spaces"].as_array().unwrap() {
        assert_eq!(s["state"], "never_tested", "{s}");
        assert_eq!(s["latest_test"], Value::Null);
    }
    assert_eq!(view["tests"], json!([]));
    assert_eq!(view["reports"], json!([]));

    approved(&w, &server, "CSE", "confined-space-entry", plant_room()).await;
    w.clock.set(at(8, 0));
    let refused = transition(&w, &server, "ivan", "CSE", "issue").await;
    assert_eq!(refused["error"], "ControlsNotConfirmed", "{refused}");

    let recorded = gas_test(&w, &server, "L2-plant-room", pass()).await;
    assert_eq!(recorded["kind"], "gas_test_recorded");
    let view = get(&w, &server, "alice", &format!("{SITE}/gas")).await;
    let room = space(&view, "L2-plant-room");
    assert_eq!(room["state"], "clear", "{room}");
    assert_eq!(room["until"], json!(at(10, 0)));
    assert_eq!(room["latest_test"], "GT-1");
    let test = &view["tests"][0];
    assert_eq!(test["id"], "GT-1");
    assert_eq!(test["space"], "L2-plant-room");
    assert_eq!(test["readings"], pass());
    assert_eq!(test["instrument"], "PID-7");
    assert_eq!(test["tested_by"], json!(w.actors["gus"]));
    assert_eq!(test["tested_at"], json!(at(8, 0)));
    assert_eq!(test["outcome"], json!({"result": "pass"}));
    assert_eq!(test["raised"], json!([]));
    assert_eq!(test["valid_until"], json!(at(10, 0)));
    assert_eq!(test["pack"]["id"], "facility-maintenance");
    assert_eq!(test["pack"]["version"], "0.5.0");

    assert_eq!(
        transition(&w, &server, "ivan", "CSE", "issue").await,
        json!({"result": "state", "state": "active"})
    );

    // Hot work 10 m from the plant room, active. It sits near a confined
    // space, so it needs a gas test of its own room too.
    approved(&w, &server, "HOT", "hot-work", office_corner()).await;
    gas_test(&w, &server, "L2-office", pass()).await;
    assert_eq!(
        transition(&w, &server, "ivan", "HOT", "issue").await,
        json!({"result": "state", "state": "active"})
    );

    // A flammable reading in the plant room suspends the hot work.
    w.clock.set(at(9, 0));
    gas_test(
        &w,
        &server,
        "L2-plant-room",
        json!({"o2": "20.9", "lel": "14", "h2s": "0", "co": "0"}),
    )
    .await;
    let view = get(&w, &server, "alice", &format!("{SITE}/gas")).await;
    let room = space(&view, "L2-plant-room");
    assert_eq!(room["state"], "unsafe", "{room}");
    assert_eq!(room["tags"], json!(["flammable-atmosphere"]));
    assert_eq!(room["since"], json!(at(9, 0)));
    assert_eq!(room["sources"], json!(["GT-3"]));
    assert_eq!(room["latest_test"], "GT-3");
    assert_eq!(
        view["tests"][2]["outcome"],
        json!({"result": "fail", "failed": ["lel"]})
    );
    assert_eq!(view["tests"][2]["raised"], json!(["flammable-atmosphere"]));
    assert_eq!(view["tests"][2]["valid_until"], Value::Null);
    let hot = get(&w, &server, "alice", &format!("{SITE}/permits/HOT")).await;
    assert_eq!(hot["state"], "suspended_system", "{hot}");

    // A pass clears it; the hot work resumes.
    gas_test(&w, &server, "L2-plant-room", pass()).await;
    let view = get(&w, &server, "alice", &format!("{SITE}/gas")).await;
    assert_eq!(space(&view, "L2-plant-room")["state"], "clear");
    assert_eq!(space(&view, "L2-plant-room")["tags"], json!([]));
    assert_eq!(
        transition(&w, &server, "ivan", "HOT", "resume").await,
        json!({"result": "state", "state": "active"})
    );

    // After the pass's 120 minutes the space reads expired, not unsafe.
    w.clock.set(at(11, 5));
    let view = get(&w, &server, "alice", &format!("{SITE}/gas")).await;
    assert_eq!(space(&view, "L2-plant-room")["state"], "expired");
    assert_eq!(space(&view, "L2-plant-room")["until"], json!(at(11, 0)));

    let mut kinds = Vec::new();
    while kinds.iter().filter(|k| *k == "gas_test_recorded").count() < 3 {
        let frame = feed
            .next_within(std::time::Duration::from_secs(5))
            .await
            .unwrap_or_else(|()| panic!("no third gas_test_recorded within 5 s; got {kinds:?}"))
            .unwrap_or_else(|| panic!("feed ended; got {kinds:?}"));
        kinds.push(frame.event.unwrap());
    }
}

/// Any actor with a role at the site may report gas, anywhere (a level
/// marks every leaf beneath it); a report is never refused for the reporter
/// (a requester included) but an outsider cannot see the site, and a test
/// needs the gas-tester role.
#[sqlx::test(migrations = "../permo-store/migrations")]
async fn report_gas_by_any_site_role(_pool: PgPoolOptions, opts: PgConnectOptions) {
    let w = World::new(&opts, NAMES).await;
    let server = w.start().await;
    w.demo_site(&server, &grants()).await;

    let (status, body) = w
        .client
        .post_signed(
            &server,
            "mallory",
            &format!("{SITE}/gas-reports"),
            &json!({"space": "L2", "gases": ["lel"], "note": "smell of gas"}),
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{body}");

    let event = ok(
        &w,
        &server,
        "alice",
        &format!("{SITE}/gas-reports"),
        json!({"space": "L2", "gases": ["lel"], "note": "Smell of gas by the boiler"}),
    )
    .await;
    assert_eq!(event["kind"], "gas_reported");
    assert_eq!(event["by"], json!(w.actors["alice"]));
    let view = get(&w, &server, "alice", &format!("{SITE}/gas")).await;
    let report = &view["reports"][0];
    assert_eq!(report["id"], "GR-1");
    assert_eq!(report["space"], "L2");
    assert_eq!(report["gases"], json!(["lel"]));
    assert_eq!(report["note"], "Smell of gas by the boiler");
    assert_eq!(report["reported_by"], json!(w.actors["alice"]));
    assert_eq!(report["leaves"], json!(["L2-office", "L2-plant-room"]));
    assert_eq!(report["raised"], json!(["flammable-atmosphere"]));
    for leaf in ["L2-office", "L2-plant-room"] {
        let s = space(&view, leaf);
        assert_eq!(s["state"], "unsafe", "{s}");
        assert_eq!(s["sources"], json!(["GR-1"]));
        assert_eq!(s["latest_test"], Value::Null);
    }
    assert_eq!(space(&view, "L1-plant-room")["state"], "never_tested");

    // A requester cannot record a test (refused and recorded) ...
    let (status, resp) = w
        .client
        .post_signed(
            &server,
            "alice",
            &format!("{SITE}/gas-tests"),
            &json!({"space": "L2-office", "readings": pass(), "instrument": "PID-7"}),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{resp}");
    assert_eq!(resp["event"]["outcome"]["error"], "Forbidden", "{resp}");
    // ... and a report names a known space and at least one known gas.
    for (body, error) in [
        (
            json!({"space": "nowhere", "gases": ["lel"], "note": ""}),
            "UnknownSpace",
        ),
        (
            json!({"space": "L2", "gases": [], "note": ""}),
            "NoGasNamed",
        ),
        (
            json!({"space": "L2", "gases": ["radon"], "note": ""}),
            "UnknownGas",
        ),
    ] {
        let (status, resp) = w
            .client
            .post_signed(&server, "bob", &format!("{SITE}/gas-reports"), &body)
            .await;
        assert_eq!(status, StatusCode::CREATED, "{resp}");
        assert_eq!(resp["event"]["outcome"]["error"], error, "{resp}");
    }
    let view = get(&w, &server, "alice", &format!("{SITE}/gas")).await;
    assert_eq!(view["reports"].as_array().unwrap().len(), 1);
    assert_eq!(view["tests"], json!([]));
}

/// Both gas routes are signed: a body without a signing ticket is `422`
/// naming `signing_ticket`, an unknown ticket `401
/// reauthentication_required`; nothing is recorded either way.
#[sqlx::test(migrations = "../permo-store/migrations")]
async fn gas_commands_need_signatures(_pool: PgPoolOptions, opts: PgConnectOptions) {
    let w = World::new(&opts, NAMES).await;
    let server = w.start().await;
    w.demo_site(&server, &grants()).await;
    let head = || {
        let store = w.store.clone();
        async move {
            store
                .head(&permo_core::SiteId::new("demo"))
                .await
                .unwrap()
                .0
        }
    };
    let before = head().await;
    let h0 = "0".repeat(64);
    let requests = [
        (
            format!("{SITE}/gas-tests"),
            json!({"space": "L2-office", "readings": pass(), "instrument": "PID-7"}),
        ),
        (
            format!("{SITE}/gas-reports"),
            json!({"space": "L2", "gases": ["lel"], "note": "smell"}),
        ),
    ];
    for (path, body) in &requests {
        let mut unsigned = body.clone();
        unsigned["statement_hash"] = json!(h0);
        let (status, resp) = w.client.post(&server, "gus", path, &unsigned).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{path}: {resp}");
        assert!(
            resp["message"].as_str().unwrap().contains("signing_ticket"),
            "{path}: {resp}"
        );
        let mut unknown = body.clone();
        unknown["statement_hash"] = json!(h0);
        unknown["signing_ticket"] = json!("pst_unknown");
        let (status, resp) = w.client.post(&server, "gus", path, &unknown).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{path}: {resp}");
        assert_eq!(resp["error"], "reauthentication_required", "{path}");
    }
    assert_eq!(head().await, before, "nothing recorded");
}

/// A reading that is not a decimal of 0 or more with at most three
/// decimals is `400`; nothing is recorded and no ticket is consumed.
#[sqlx::test(migrations = "../permo-store/migrations")]
async fn bad_reading_is_400(_pool: PgPoolOptions, opts: PgConnectOptions) {
    let w = World::new(&opts, NAMES).await;
    let server = w.start().await;
    w.trained_demo_site(&server, &grants()).await;
    let before = w
        .store
        .head(&permo_core::SiteId::new("demo"))
        .await
        .unwrap()
        .0;
    for bad in ["-1", "abc", "", "1e3", "1.2345", "NaN"] {
        let (status, resp) = w
            .client
            .post_signed(
                &server,
                "gus",
                &format!("{SITE}/gas-tests"),
                &json!({
                    "space": "L2-office",
                    "readings": {"o2": bad},
                    "instrument": "PID-7",
                }),
            )
            .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{bad:?}: {resp}");
        assert_eq!(resp["error"], "bad_request", "{bad:?}: {resp}");
        assert!(resp["message"].as_str().unwrap().contains("o2"), "{resp}");
    }
    assert_eq!(
        w.store
            .head(&permo_core::SiteId::new("demo"))
            .await
            .unwrap()
            .0,
        before,
        "nothing recorded"
    );
    // A numeric JSON reading is not a string: 422, as any wrong type.
    let (status, resp) = w
        .client
        .post_signed(
            &server,
            "gus",
            &format!("{SITE}/gas-tests"),
            &json!({"space": "L2-office", "readings": {"o2": 20.9}, "instrument": "PID-7"}),
        )
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{resp}");
    // The good readings still record.
    gas_test(&w, &server, "L2-office", pass()).await;
}

/// The permit view says, for an evidence control, which leaf spaces of the
/// work volume are covered by a passing test and which are not; the
/// catalog says which permit types need a gas test.
#[sqlx::test(migrations = "../permo-store/migrations")]
async fn permit_view_shows_gas_evidence(_pool: PgPoolOptions, opts: PgConnectOptions) {
    let w = World::new(&opts, NAMES).await;
    let server = w.start().await;
    w.trained_demo_site(&server, &grants()).await;

    let catalog = get(&w, &server, "alice", &format!("{SITE}/catalog")).await;
    let rule = |id: &str| {
        catalog["permit_types"]
            .as_array()
            .unwrap()
            .iter()
            .find(|p| p["id"] == format!("facility-maintenance/{id}"))
            .unwrap()["gas_test"]
            .clone()
    };
    assert_eq!(rule("confined-space-entry"), "required");
    assert_eq!(rule("hot-work"), "none");

    // A volume across the stacked L1 and L2 plant rooms, then one partly
    // outside the mapped rooms (into the L2 floor east of the plant room).
    let both = boxed([2.0, 2.0, 2.0], [8.0, 8.0, 6.0]);
    approved(&w, &server, "CSE", "confined-space-entry", both).await;
    let beyond = boxed([5.0, 1.0, 4.5], [12.0, 9.0, 7.5]);
    approved(&w, &server, "OUT", "confined-space-entry", beyond).await;
    let view = get(&w, &server, "alice", &format!("{SITE}/permits/CSE")).await;
    let control = &view["controls"][0];
    assert_eq!(control["kind"], "gas-test", "{view}");
    assert_eq!(
        control["evidence"],
        json!({"covered": [], "missing": ["L1-plant-room", "L2-plant-room"], "outside": false})
    );

    w.clock.set(at(8, 0));
    gas_test(&w, &server, "L2-plant-room", pass()).await;
    let view = get(&w, &server, "alice", &format!("{SITE}/permits/CSE")).await;
    assert_eq!(
        view["controls"][0]["evidence"],
        json!({
            "covered": [{"space": "L2-plant-room", "test": "GT-1", "until": at(10, 0)}],
            "missing": ["L1-plant-room"],
            "outside": false,
        }),
        "{view}"
    );
    // Issue is refused, naming nothing but the unmet control.
    let refused = transition(&w, &server, "ivan", "CSE", "issue").await;
    assert_eq!(refused["error"], "ControlsNotConfirmed", "{refused}");
    // The plant room's pass covers only the room of the other permit: the
    // rest is outside the mapped rooms, which nothing can cover.
    let view = get(&w, &server, "alice", &format!("{SITE}/permits/OUT")).await;
    assert_eq!(
        view["controls"][0]["evidence"],
        json!({
            "covered": [{"space": "L2-plant-room", "test": "GT-1", "until": at(10, 0)}],
            "missing": [],
            "outside": true,
        }),
        "{view}"
    );
    let refused = transition(&w, &server, "ivan", "OUT", "issue").await;
    assert_eq!(refused["error"], "ControlsNotConfirmed", "{refused}");

    gas_test(&w, &server, "L1-plant-room", pass()).await;
    let view = get(&w, &server, "alice", &format!("{SITE}/permits/CSE")).await;
    assert_eq!(
        view["controls"][0]["evidence"]["missing"],
        json!([]),
        "{view}"
    );
    assert_eq!(
        view["controls"][0]["evidence"]["covered"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    let listed = get(&w, &server, "alice", &format!("{SITE}/permits")).await;
    let cse = listed
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["id"] == "CSE")
        .unwrap();
    assert_eq!(
        cse["controls"][0]["evidence"],
        view["controls"][0]["evidence"]
    );
}

/// A caller holding the override role who is refused by the gas or lockout
/// rules is told why, in plain language; anyone else, and anyone the rules
/// allow, gets none.
#[sqlx::test(migrations = "../permo-store/migrations")]
async fn permit_view_explains_blocked_override(_pool: PgPoolOptions, opts: PgConnectOptions) {
    let w = World::new(&opts, NAMES).await;
    let server = w.start().await;
    w.trained_demo_site(&server, &grants()).await;
    let view = |who: &'static str, id: &'static str| {
        let (w, server) = (&w, &server);
        async move { get(w, server, who, &format!("{SITE}/permits/{id}")).await }
    };

    // No passing gas test covers the plant room.
    requested(&w, &server, "CSE", "confined-space-entry", plant_room()).await;
    let cse = view("oscar", "CSE").await;
    assert_eq!(cse["can_override"], false, "{cse}");
    assert_eq!(
        cse["override_blocked"], "No passing gas test covers Level 2 plant room",
        "{cse}"
    );
    // Only for a caller who holds the override role.
    for who in ["alice", "ivan", "gus"] {
        assert_eq!(view(who, "CSE").await["override_blocked"], Value::Null);
    }
    w.clock.set(at(8, 0));
    gas_test(&w, &server, "L2-plant-room", pass()).await;
    let cse = view("oscar", "CSE").await;
    assert_eq!(cse["can_override"], true, "{cse}");
    assert_eq!(cse["override_blocked"], Value::Null);

    // The air in the office is unsafe for hot work.
    requested(&w, &server, "HOT", "hot-work", office_corner()).await;
    assert_eq!(view("oscar", "HOT").await["can_override"], true);
    gas_test(
        &w,
        &server,
        "L2-office",
        json!({"o2": "20.9", "lel": "14", "h2s": "0", "co": "0"}),
    )
    .await;
    let hot = view("oscar", "HOT").await;
    assert_eq!(hot["can_override"], false, "{hot}");
    assert_eq!(
        hot["override_blocked"], "The air in Level 2 office is unsafe",
        "{hot}"
    );
    assert_eq!(view("alice", "HOT").await["override_blocked"], Value::Null);

    // Live work on a locked-out system.
    ok(
        &w,
        &server,
        "ian",
        &format!("{SITE}/systems"),
        json!({"system": {
            "id": "lv-board",
            "name": "LV board 2",
            "kind": "electrical",
            "serves": ["L1-plant-room"],
            "points": [{"id": "b1", "name": "Breaker 2.4", "space": "L1-plant-room", "method": "Open, lock and tag"}],
        }}),
    )
    .await;
    create_permit(
        &w,
        &server,
        "MAINT",
        "general-maintenance",
        boxed([20.0, 0.0, 0.0], [21.0, 10.0, 4.0]),
        json!([{"system": "lv-board", "need": "live"}]),
    )
    .await;
    assert_eq!(
        transition(&w, &server, "alice", "MAINT", "request").await,
        json!({"result": "state", "state": "requested"})
    );
    assert_eq!(view("oscar", "MAINT").await["can_override"], true);
    ok(
        &w,
        &server,
        "ian",
        &format!("{SITE}/certificates"),
        json!({"certificate": "C1", "systems": ["lv-board"]}),
    )
    .await;
    ok(
        &w,
        &server,
        "ian",
        &format!("{SITE}/certificates/C1/locks"),
        json!({"system": "lv-board", "point": "b1"}),
    )
    .await;
    let maint = view("oscar", "MAINT").await;
    assert_eq!(maint["can_override"], false, "{maint}");
    assert_eq!(
        maint["override_blocked"], "LV board 2 is locked out",
        "{maint}"
    );
    assert_eq!(
        view("alice", "MAINT").await["override_blocked"],
        Value::Null
    );

    // Work that needs an isolation no Verified certificate gives.
    ok(
        &w,
        &server,
        "ian",
        &format!("{SITE}/systems"),
        json!({"system": {
            "id": "feed",
            "name": "Feeder",
            "kind": "electrical",
            "serves": ["L3-roof-access"],
            "points": [{"id": "f1", "name": "Feeder breaker", "space": "L3-roof-access", "method": "Open, lock and tag"}],
        }}),
    )
    .await;
    create_permit(
        &w,
        &server,
        "ELEC",
        "electrical-work",
        boxed([45.0, 20.0, 8.0], [46.0, 21.0, 9.0]),
        json!([{"system": "feed", "need": "isolated"}]),
    )
    .await;
    assert_eq!(
        transition(&w, &server, "alice", "ELEC", "request").await,
        json!({"result": "state", "state": "requested"})
    );
    let elec = view("oscar", "ELEC").await;
    assert_eq!(elec["can_override"], false, "{elec}");
    assert_eq!(
        elec["override_blocked"], "The isolation is not verified",
        "{elec}"
    );
    for who in ["alice", "ivan"] {
        assert_eq!(view(who, "ELEC").await["override_blocked"], Value::Null);
    }
}

/// Under a pack that marks floors (facility-maintenance 0.5.0) the gas view
/// says so and lists every level and the site as a floor, beside the rooms;
/// an h2s report on L2 marks the level itself. Under 0.4.0 (no
/// `mark_floor`) only rooms are listed and `mark_floor` is false.
#[sqlx::test(migrations = "../permo-store/migrations")]
async fn gas_view_lists_floors_when_pack_marks_floors(
    _pool: PgPoolOptions,
    opts: PgConnectOptions,
) {
    let w = World::new(&opts, NAMES).await;
    let server = w.start().await;
    w.demo_site(&server, &grants()).await;
    let view = get(&w, &server, "alice", &format!("{SITE}/gas")).await;
    assert_eq!(view["mark_floor"], true, "{view}");
    let floors: Vec<&str> = view["spaces"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|s| s["floor"] == true)
        .map(|s| s["space"].as_str().unwrap())
        .collect();
    assert_eq!(floors, ["L1", "L2", "L3", "building"], "{view}");
    assert_eq!(space(&view, "L2-office")["floor"], false);
    assert_eq!(space(&view, "L2")["state"], "never_tested");

    ok(
        &w,
        &server,
        "alice",
        &format!("{SITE}/gas-reports"),
        json!({"space": "L2", "gases": ["h2s"], "note": "Smell of rotten eggs"}),
    )
    .await;
    let view = get(&w, &server, "alice", &format!("{SITE}/gas")).await;
    let level = space(&view, "L2");
    assert_eq!(level["floor"], true, "{level}");
    assert_eq!(level["state"], "unsafe", "{level}");
    assert_eq!(level["sources"], json!(["GR-1"]));
    assert_eq!(space(&view, "L2-office")["state"], "unsafe");
    assert_eq!(space(&view, "L1")["state"], "never_tested");
    server.stop().await;
}

#[sqlx::test(migrations = "../permo-store/migrations")]
async fn gas_view_lists_no_floors_without_mark_floor(_pool: PgPoolOptions, opts: PgConnectOptions) {
    let w = World::new(&opts, NAMES).await;
    let server = w.start().await;
    let old = w
        .store
        .publish_pack(
            &permo_pack::read_pack_sources(std::path::Path::new(&format!(
                "{}/crates/permo-events/tests/golden/facility-maintenance-v4",
                common::ROOT
            )))
            .unwrap(),
            at(6, 0),
        )
        .await
        .unwrap();
    let (status, body) = w
        .client
        .post(
            &server,
            "root",
            "/api/sites",
            &json!({
                "site": "demo",
                "site_model_toml": std::fs::read_to_string(format!("{}/scenarios/sites/demo-building.toml", common::ROOT)).unwrap(),
                "vocabulary_toml": std::fs::read_to_string(format!("{}/packs/_vocabulary/hazards.toml", common::ROOT)).unwrap(),
                "packs": [old],
                "admins": [w.actors["root"]],
            }),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    ok(
        &w,
        &server,
        "root",
        &format!("{SITE}/gas-reports"),
        json!({"space": "L2", "gases": ["h2s"], "note": "Smell of rotten eggs"}),
    )
    .await;
    let view = get(&w, &server, "root", &format!("{SITE}/gas")).await;
    assert_eq!(view["mark_floor"], false, "{view}");
    for s in view["spaces"].as_array().unwrap() {
        assert_eq!(s["floor"], false, "{s}");
    }
    // The report marked the rooms only.
    assert_eq!(space(&view, "L2-office")["state"], "unsafe");
    assert!(
        view["spaces"]
            .as_array()
            .unwrap()
            .iter()
            .all(|s| s["space"] != "L2"),
        "{view}"
    );
    server.stop().await;
}
