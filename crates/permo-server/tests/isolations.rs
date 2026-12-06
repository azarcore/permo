#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

//! The isolation API over a real server (isolations design §5.1–§5.3):
//! systems and certificates, joining and leaving, lost isolations, and
//! what the permit view says about them.

mod common;

use common::{Server, World, at, boxed, window};
use reqwest::StatusCode;
use serde_json::{Value, json};
use sqlx::postgres::{PgConnectOptions, PgPoolOptions};

const SITE: &str = "/api/sites/demo";
const NAMES: &[&str] = &["root", "alice", "bob", "ivan", "ian", "mallory"];

fn grants() -> [(&'static str, &'static str); 4] {
    [
        ("alice", "requester"),
        ("bob", "area-authority"),
        ("ivan", "issuer"),
        ("ian", "isolation-authority"),
    ]
}

/// `lv-board`, two points, serving the L2 office and plant room.
fn lv_board() -> Value {
    json!({
        "id": "lv-board",
        "name": "LV board 2",
        "kind": "electrical",
        "serves": ["L2-office", "L2-plant-room"],
        "points": [
            {"id": "b1", "name": "Breaker 2.4", "space": "L2-plant-room", "method": "Open breaker 2.4, lock and tag"},
            {"id": "b2", "name": "Isolator 2.1", "space": "L2-office", "method": "Open isolator, lock and tag"},
        ],
    })
}

fn office() -> Value {
    boxed([22.0, 2.0, 4.0], [30.0, 10.0, 8.0])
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

/// `lv-board` defined; certificate `C1` over it planned, both points
/// locked and verified, by `ian`.
async fn verified_c1(w: &World, server: &Server) {
    ok(
        w,
        server,
        "ian",
        &format!("{SITE}/systems"),
        json!({"system": lv_board()}),
    )
    .await;
    ok(
        w,
        server,
        "ian",
        &format!("{SITE}/certificates"),
        json!({"certificate": "C1", "systems": ["lv-board"]}),
    )
    .await;
    for point in ["b1", "b2"] {
        ok(
            w,
            server,
            "ian",
            &format!("{SITE}/certificates/C1/locks"),
            json!({"system": "lv-board", "point": point}),
        )
        .await;
    }
    ok(
        w,
        server,
        "ian",
        &format!("{SITE}/certificates/C1/verify"),
        json!({}),
    )
    .await;
}

/// Electrical permit `E1` in the L2 office needing `lv-board` isolated,
/// requested and approved.
async fn e1_approved(w: &World, server: &Server) {
    let (status, resp) = w
        .client
        .post(
            server,
            "alice",
            &format!("{SITE}/permits"),
            &json!({
                "permit": "E1",
                "permit_type": "facility-maintenance/electrical-work",
                "holder": w.actors["alice"],
                "volume": office(),
                "window": window(8, 16),
                "systems": [{"system": "lv-board", "need": "isolated"}],
            }),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{resp}");
    assert_eq!(resp["event"]["outcome"], json!({"result": "ok"}), "{resp}");
    assert_eq!(
        resp["event"]["systems"],
        json!([{"system": "lv-board", "need": "isolated"}])
    );
    assert_eq!(
        transition(w, server, "alice", "E1", "request").await,
        json!({"result": "state", "state": "requested"})
    );
    assert_eq!(
        transition(w, server, "bob", "E1", "approve").await,
        json!({"result": "state", "state": "approved"})
    );
}

/// Define, plan, lock both points, verify, join, issue, report lost: the
/// joined Active permit is suspended by the system, over HTTP, and the
/// live feed carries every isolation event.
#[sqlx::test(migrations = "../permo-store/migrations")]
async fn sr_iso_007_isolation_lifecycle_over_http(_pool: PgPoolOptions, opts: PgConnectOptions) {
    let w = World::new(&opts, NAMES).await;
    let server = w.start().await;
    w.trained_demo_site(&server, &grants()).await;
    let mut feed = w
        .client
        .stream(&server, "bob", "/api/sites/demo/stream")
        .await;

    verified_c1(&w, &server).await;
    // An outsider cannot tell the site exists.
    let (status, body) = w
        .client
        .get(&server, "mallory", &format!("{SITE}/isolations"))
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{body}");
    assert_eq!(body["error"], "not_found");
    let view = get(&w, &server, "alice", &format!("{SITE}/isolations")).await;
    assert_eq!(view["systems"][0]["id"], "lv-board", "{view}");
    assert_eq!(view["systems"][0]["name"], "LV board 2");
    assert_eq!(view["systems"][0]["retired"], false);
    assert_eq!(view["systems"][0]["held_by"], json!(["C1"]));
    assert_eq!(
        view["systems"][0]["points"][0],
        json!({"id": "b1", "name": "Breaker 2.4", "space": "L2-plant-room", "method": "Open breaker 2.4, lock and tag"})
    );
    let c1 = &view["certificates"][0];
    assert_eq!(c1["id"], "C1", "{view}");
    assert_eq!(c1["state"], "verified");
    assert_eq!(c1["systems"], json!(["lv-board"]));
    assert_eq!(c1["points"][0]["locked_by"], json!(w.actors["ian"]));
    assert_eq!(c1["points"][1]["point"], "b2");
    assert_eq!(c1["verified_by"], json!(w.actors["ian"]));
    assert!(c1["verified_at"].is_string(), "{c1}");
    assert_eq!(c1["lost"], Value::Null);
    assert_eq!(c1["joined"], json!([]));

    e1_approved(&w, &server).await;
    let joined = ok(
        &w,
        &server,
        "alice",
        &format!("{SITE}/permits/E1/isolations"),
        json!({"certificate": "C1"}),
    )
    .await;
    assert_eq!(joined["kind"], "isolation_joined");
    w.clock.set(at(8, 0));
    assert_eq!(
        transition(&w, &server, "ivan", "E1", "issue").await,
        json!({"result": "state", "state": "active"})
    );

    w.clock.set(at(9, 0));
    let lost = ok(
        &w,
        &server,
        "bob",
        &format!("{SITE}/certificates/C1/lost"),
        json!({"reason": "Breaker 2.4 found closed"}),
    )
    .await;
    assert_eq!(lost["kind"], "isolation_lost");
    let e1 = get(&w, &server, "alice", &format!("{SITE}/permits/E1")).await;
    assert_eq!(e1["state"], "suspended_system", "{e1}");
    let c1 = &get(&w, &server, "alice", &format!("{SITE}/isolations")).await["certificates"][0];
    assert_eq!(c1["state"], "lost", "{c1}");
    assert_eq!(c1["joined"], json!(["E1"]));
    assert_eq!(c1["lost"]["reason"], "Breaker 2.4 found closed");
    assert_eq!(c1["lost"]["by"], json!(w.actors["bob"]));
    assert!(c1["lost"]["at"].is_string(), "{c1}");

    // Resume is refused while joined to the lost certificate.
    let resumed = transition(&w, &server, "ivan", "E1", "resume").await;
    assert_eq!(resumed["error"], "JoinedToLostIsolation", "{resumed}");

    // The holder leaves the lost certificate (DELETE, signed in the body).
    let (status, left) = w
        .client
        .delete_signed(
            &server,
            "alice",
            &format!("{SITE}/permits/E1/isolations/C1"),
            &json!({}),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{left}");
    assert_eq!(left["event"]["kind"], "isolation_left");
    assert_eq!(left["event"]["outcome"], json!({"result": "ok"}), "{left}");

    // Nothing joined: it can be removed; a retired system is listed so.
    ok(
        &w,
        &server,
        "ian",
        &format!("{SITE}/certificates/C1/remove"),
        json!({}),
    )
    .await;
    ok(
        &w,
        &server,
        "ian",
        &format!("{SITE}/systems/lv-board/retire"),
        json!({}),
    )
    .await;
    let view = get(&w, &server, "alice", &format!("{SITE}/isolations")).await;
    assert_eq!(view["certificates"][0]["state"], "removed", "{view}");
    assert_eq!(view["systems"][0]["retired"], true, "{view}");
    assert_eq!(view["systems"][0]["held_by"], json!([]));

    // Read the feed up to the last command (the retirement).
    let mut kinds = Vec::new();
    while kinds.last().map(String::as_str) != Some("system_retired") {
        let frame = feed
            .next_within(std::time::Duration::from_secs(5))
            .await
            .unwrap_or_else(|()| panic!("no system_retired within 5 s; got {kinds:?}"))
            .unwrap_or_else(|| panic!("feed ended; got {kinds:?}"));
        kinds.push(frame.event.unwrap());
    }
    for kind in [
        "system_defined",
        "isolation_planned",
        "point_locked",
        "isolation_verified",
        "isolation_joined",
        "isolation_lost",
        "isolation_left",
        "isolation_removed",
        "system_retired",
    ] {
        assert!(kinds.iter().any(|k| k == kind), "{kind} not in {kinds:?}");
    }
}

/// Any actor with a role at the site may report a certificate lost (a
/// requester included); an outsider cannot even see the site.
#[sqlx::test(migrations = "../permo-store/migrations")]
async fn report_lost_by_any_site_role(_pool: PgPoolOptions, opts: PgConnectOptions) {
    let w = World::new(&opts, NAMES).await;
    let server = w.start().await;
    w.trained_demo_site(&server, &grants()).await;
    verified_c1(&w, &server).await;

    let (status, body) = w
        .client
        .post_signed(
            &server,
            "mallory",
            &format!("{SITE}/certificates/C1/lost"),
            &json!({"reason": "seen open"}),
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{body}");

    let event = ok(
        &w,
        &server,
        "alice",
        &format!("{SITE}/certificates/C1/lost"),
        json!({"reason": "Tag missing from breaker 2.4"}),
    )
    .await;
    assert_eq!(event["by"], json!(w.actors["alice"]));
    let view = get(&w, &server, "alice", &format!("{SITE}/isolations")).await;
    assert_eq!(view["certificates"][0]["state"], "lost", "{view}");
    assert_eq!(
        view["certificates"][0]["lost"]["by"],
        json!(w.actors["alice"])
    );
    // Reporting again is an accepted no-op that keeps the first report.
    ok(
        &w,
        &server,
        "bob",
        &format!("{SITE}/certificates/C1/lost"),
        json!({"reason": "again"}),
    )
    .await;
    let view = get(&w, &server, "alice", &format!("{SITE}/isolations")).await;
    assert_eq!(
        view["certificates"][0]["lost"]["reason"],
        "Tag missing from breaker 2.4"
    );
    // Other isolation commands are refused (and recorded) without the role.
    let (status, resp) = w
        .client
        .post_signed(
            &server,
            "alice",
            &format!("{SITE}/certificates"),
            &json!({"certificate": "C2", "systems": ["lv-board"]}),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{resp}");
    assert_eq!(resp["event"]["outcome"]["error"], "Forbidden", "{resp}");
}

/// Every isolation route is signed: a body without a signing ticket is
/// `422` naming `signing_ticket`, an unknown ticket `401
/// reauthentication_required`; nothing is recorded either way.
#[sqlx::test(migrations = "../permo-store/migrations")]
async fn isolation_commands_need_signatures(_pool: PgPoolOptions, opts: PgConnectOptions) {
    let w = World::new(&opts, NAMES).await;
    let server = w.start().await;
    w.demo_site(&server, &grants()).await;
    let head = |w: &World| {
        let store = w.store.clone();
        async move {
            store
                .head(&permo_core::SiteId::new("demo"))
                .await
                .unwrap()
                .0
        }
    };
    let before = head(&w).await;
    let h0 = "0".repeat(64);
    let requests: Vec<(&str, String, Value)> = vec![
        (
            "POST",
            format!("{SITE}/systems"),
            json!({"system": lv_board()}),
        ),
        ("POST", format!("{SITE}/systems/lv-board/retire"), json!({})),
        (
            "POST",
            format!("{SITE}/certificates"),
            json!({"certificate": "C1", "systems": ["lv-board"]}),
        ),
        (
            "POST",
            format!("{SITE}/certificates/C1/locks"),
            json!({"system": "lv-board", "point": "b1"}),
        ),
        ("POST", format!("{SITE}/certificates/C1/verify"), json!({})),
        ("POST", format!("{SITE}/certificates/C1/remove"), json!({})),
        (
            "POST",
            format!("{SITE}/certificates/C1/lost"),
            json!({"reason": "seen open"}),
        ),
        (
            "POST",
            format!("{SITE}/permits/E1/isolations"),
            json!({"certificate": "C1"}),
        ),
        (
            "DELETE",
            format!("{SITE}/permits/E1/isolations/C1"),
            json!({}),
        ),
    ];
    for (method, path, body) in &requests {
        let send = |body: Value| {
            let (w, server) = (&w, &server);
            async move {
                if *method == "POST" {
                    w.client.post(server, "ian", path, &body).await
                } else {
                    w.client.delete_json(server, "ian", path, &body).await
                }
            }
        };
        let mut unsigned = body.clone();
        unsigned["statement_hash"] = json!(h0);
        let (status, resp) = send(unsigned).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{path}: {resp}");
        assert!(
            resp["message"].as_str().unwrap().contains("signing_ticket"),
            "{path}: {resp}"
        );
        let mut unknown = body.clone();
        unknown["statement_hash"] = json!(h0);
        unknown["signing_ticket"] = json!("pst_unknown");
        let (status, resp) = send(unknown).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{path}: {resp}");
        assert_eq!(resp["error"], "reauthentication_required", "{path}");
    }
    assert_eq!(head(&w).await, before, "nothing recorded");
}

/// The permit view says, per system, which Verified certificate covers it
/// and which certificates the permit joined, and what the caller may join
/// and leave; the catalog says which permit types need isolation.
#[sqlx::test(migrations = "../permo-store/migrations")]
async fn permit_view_shows_coverage(_pool: PgPoolOptions, opts: PgConnectOptions) {
    let w = World::new(&opts, NAMES).await;
    let server = w.start().await;
    w.trained_demo_site(&server, &grants()).await;
    ok(
        &w,
        &server,
        "ian",
        &format!("{SITE}/systems"),
        json!({"system": lv_board()}),
    )
    .await;
    e1_approved(&w, &server).await;

    let e1 = get(&w, &server, "alice", &format!("{SITE}/permits/E1")).await;
    assert_eq!(
        e1["systems"],
        json!([{"system": "lv-board", "need": "isolated", "covered_by": null, "joined": [], "satisfied": false}]),
        "{e1}"
    );
    assert_eq!(e1["can_join"], json!([]));
    assert_eq!(e1["can_leave"], json!([]));

    // Planned and partly locked: not yet covering.
    ok(
        &w,
        &server,
        "ian",
        &format!("{SITE}/certificates"),
        json!({"certificate": "C1", "systems": ["lv-board"]}),
    )
    .await;
    for point in ["b1", "b2"] {
        ok(
            &w,
            &server,
            "ian",
            &format!("{SITE}/certificates/C1/locks"),
            json!({"system": "lv-board", "point": point}),
        )
        .await;
    }
    let e1 = get(&w, &server, "alice", &format!("{SITE}/permits/E1")).await;
    assert_eq!(e1["systems"][0]["covered_by"], Value::Null, "{e1}");
    assert_eq!(e1["can_join"], json!([]));
    ok(
        &w,
        &server,
        "ian",
        &format!("{SITE}/certificates/C1/verify"),
        json!({}),
    )
    .await;

    // Verified: covered, joinable by the holder only.
    let e1 = get(&w, &server, "alice", &format!("{SITE}/permits/E1")).await;
    assert_eq!(e1["systems"][0]["covered_by"], "C1", "{e1}");
    assert_eq!(e1["systems"][0]["joined"], json!([]));
    // Covered but not joined: the gate is not met yet.
    assert_eq!(e1["systems"][0]["satisfied"], false);
    assert_eq!(e1["can_join"], json!(["C1"]));
    let bobs = get(&w, &server, "bob", &format!("{SITE}/permits/E1")).await;
    assert_eq!(bobs["can_join"], json!([]), "{bobs}");

    ok(
        &w,
        &server,
        "alice",
        &format!("{SITE}/permits/E1/isolations"),
        json!({"certificate": "C1"}),
    )
    .await;
    let e1 = get(&w, &server, "alice", &format!("{SITE}/permits/E1")).await;
    assert_eq!(
        e1["systems"],
        json!([{"system": "lv-board", "need": "isolated", "covered_by": "C1", "joined": ["C1"], "satisfied": true}]),
        "{e1}"
    );
    assert_eq!(e1["can_join"], json!([]));
    assert_eq!(e1["can_leave"], json!(["C1"]));
    // The area authority may leave for it while it is Approved.
    let bobs = get(&w, &server, "bob", &format!("{SITE}/permits/E1")).await;
    assert_eq!(bobs["can_leave"], json!(["C1"]), "{bobs}");
    // Once Active, nobody may leave (the certificate is not lost).
    w.clock.set(at(8, 0));
    transition(&w, &server, "ivan", "E1", "issue").await;
    let e1 = get(&w, &server, "alice", &format!("{SITE}/permits/E1")).await;
    assert_eq!(e1["state"], "active", "{e1}");
    assert_eq!(e1["can_leave"], json!([]));
    assert_eq!(e1["systems"][0]["satisfied"], true);
    // Reported lost: still joined, no longer satisfied; it may be left now.
    ok(
        &w,
        &server,
        "bob",
        &format!("{SITE}/certificates/C1/lost"),
        json!({"reason": "Breaker 2.4 found closed"}),
    )
    .await;
    let e1 = get(&w, &server, "alice", &format!("{SITE}/permits/E1")).await;
    assert_eq!(e1["systems"][0]["joined"], json!(["C1"]), "{e1}");
    assert_eq!(e1["systems"][0]["covered_by"], Value::Null);
    assert_eq!(e1["systems"][0]["satisfied"], false);
    assert_eq!(e1["can_leave"], json!(["C1"]));

    let catalog = get(&w, &server, "alice", &format!("{SITE}/catalog")).await;
    let isolation_of = |id: &str| {
        catalog["permit_types"]
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["id"] == id)
            .unwrap()["isolation"]
            .clone()
    };
    assert_eq!(
        isolation_of("facility-maintenance/electrical-work"),
        "required"
    );
    assert_eq!(
        isolation_of("facility-maintenance/gas-line-work"),
        "required"
    );
    assert_eq!(isolation_of("facility-maintenance/hot-work"), "none");
}

/// Live work on a system that becomes locked out turns Red; the permit
/// view's reason names the system by its name (the reason code keeps the
/// id, a wire format).
#[sqlx::test(migrations = "../permo-store/migrations")]
async fn locked_out_reason_names_the_system(_pool: PgPoolOptions, opts: PgConnectOptions) {
    let w = World::new(&opts, NAMES).await;
    let server = w.start().await;
    w.trained_demo_site(&server, &grants()).await;
    ok(
        &w,
        &server,
        "ian",
        &format!("{SITE}/systems"),
        json!({"system": lv_board()}),
    )
    .await;
    let (status, resp) = w
        .client
        .post(
            &server,
            "alice",
            &format!("{SITE}/permits"),
            &json!({
                "permit": "T1",
                "permit_type": "facility-maintenance/hot-work",
                "holder": w.actors["alice"],
                "volume": office(),
                "window": window(8, 16),
                "systems": [{"system": "lv-board", "need": "live"}],
            }),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{resp}");
    transition(&w, &server, "alice", "T1", "request").await;
    transition(&w, &server, "bob", "T1", "approve").await;
    w.clock.set(at(8, 0));
    transition(&w, &server, "ivan", "T1", "issue").await;
    let t1 = get(&w, &server, "alice", &format!("{SITE}/permits/T1")).await;
    assert_eq!(t1["systems"][0]["satisfied"], true, "{t1}");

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
    let t1 = get(&w, &server, "alice", &format!("{SITE}/permits/T1")).await;
    assert_eq!(t1["state"], "suspended_system", "{t1}");
    let reason = &t1["last_decision"]["reasons"][0];
    assert_eq!(reason["code"], "system-locked-out:lv-board:C1", "{t1}");
    assert_eq!(
        reason["message"],
        "System LV board 2 is locked out under certificate C1"
    );
    assert_eq!(
        t1["systems"],
        json!([{"system": "lv-board", "need": "live", "covered_by": null, "joined": [], "satisfied": false}])
    );
}
