#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

//! Emergency override end to end over a real server: the override, its
//! neighbour suspension on the live feed, and its expiry while the whole
//! server is down.

mod common;

use std::time::Duration;

use common::{Server, World, at, boxed, window};
use permo_server::{EventTime, serve_on_with};
use reqwest::StatusCode;
use serde_json::{Value, json};
use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use tokio::sync::oneshot;

const GAS: &str = "/api/sites/demo/permits/GAS";
const HOT: &str = "/api/sites/demo/permits/HOT";

/// Creates permit `id`; gas-line work (`isolation = "required"`) names
/// `gas-supply` isolated and its holder joins it to the verified `c-gas`.
async fn create(w: &World, server: &Server, id: &str, permit_type: &str, volume: Value) {
    let gas = permit_type == "facility-maintenance/gas-line-work";
    let systems = if gas { common::gas_needs() } else { json!([]) };
    let (status, body) = w
        .client
        .post(
            server,
            "alice",
            "/api/sites/demo/permits",
            &json!({
                "permit": id,
                "permit_type": permit_type,
                "holder": w.actors["alice"],
                "volume": volume,
                "window": window(8, 16),
                "systems": systems,
            }),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    assert_eq!(body["event"]["outcome"], json!({"result": "ok"}), "{body}");
    if gas {
        w.join_gas(server, "alice", id).await;
    }
}

/// A signed transition; returns the recorded outcome.
async fn transition(w: &World, server: &Server, who: &str, permit: &str, name: &str) -> Value {
    let (status, body) = w
        .client
        .post_signed(
            server,
            who,
            &format!("/api/sites/demo/permits/{permit}/transitions"),
            &json!({"transition": {"name": name}}),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    body["event"]["outcome"].clone()
}

async fn view(w: &World, server: &Server, path: &str) -> Value {
    let (status, view) = w.client.get(server, "bob", path).await;
    assert_eq!(status, StatusCode::OK, "{view}");
    view
}

/// Gas-line work is Active; hot work next to it is refused approval (Red)
/// and stays Requested. The override authority re-authenticates (signing
/// ticket) and overrides the hot work for one minute: it becomes
/// `active_overridden` and the Active gas work is suspended by the system,
/// both carried by the live feed. The override expires while the whole
/// server is down: the new server's startup tick returns the hot work to
/// its origin gate (`requested`, activity removed; ruling S11) within one
/// second, with no client request, and the event reaches the feed. The gas
/// work stays suspended by the system until a person resumes it.
#[sqlx::test(migrations = "../permo-store/migrations")]
async fn sr_ovr_003_override_expiry_survives_restart(_pool: PgPoolOptions, opts: PgConnectOptions) {
    let w = World::new(&opts, &["root", "alice", "bob", "ivan", "oscar"]).await;
    let (actors, client, clock, store) = (&w.actors, &w.client, &w.clock, &w.store);
    let server = w.start().await;
    w.trained_demo_site(
        &server,
        &[
            ("alice", "requester"),
            ("bob", "area-authority"),
            ("ivan", "issuer"),
            ("oscar", "override-authority"),
        ],
    )
    .await;

    // The area authority watches the live feed from here on.
    let mut feed = client
        .stream(&server, "bob", "/api/sites/demo/stream")
        .await;

    // Gas-line work under a verified gas isolation, taken to Active at
    // 08:00.
    w.verified_gas_isolation(&server, "root").await;
    create(
        &w,
        &server,
        "GAS",
        "facility-maintenance/gas-line-work",
        boxed([0.0, 0.0, 4.0], [10.0, 10.0, 8.0]),
    )
    .await;
    transition(&w, &server, "alice", "GAS", "request").await;
    transition(&w, &server, "bob", "GAS", "approve").await;
    clock.set(at(8, 0));
    let outcome = transition(&w, &server, "ivan", "GAS", "issue").await;
    assert_eq!(outcome, json!({"result": "state", "state": "active"}));

    // Hot work 5 m away: its approval is refused (Red), it stays Requested.
    clock.set(at(8, 5));
    create(
        &w,
        &server,
        "HOT",
        "facility-maintenance/hot-work",
        boxed([15.0, 0.0, 4.0], [16.0, 10.0, 8.0]),
    )
    .await;
    transition(&w, &server, "alice", "HOT", "request").await;
    let outcome = transition(&w, &server, "bob", "HOT", "approve").await;
    assert_eq!(outcome["error"], "Blocked", "{outcome}");
    assert_eq!(view(&w, &server, HOT).await["state"], "requested");

    // The override authority overrides it for one minute, signing with a
    // fresh ticket.
    let (status, body) = client
        .post_signed(
            &server,
            "oscar",
            "/api/sites/demo/permits/HOT/override",
            &json!({
                "reason": "Gas main must be cut to isolate a fire",
                "category": "life-safety",
                "duration_minutes": 1,
            }),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    assert_eq!(
        body["event"]["outcome"],
        json!({"result": "state", "state": "active_overridden"}),
        "{body}"
    );
    let overridden_seq = body["seq"].as_i64().unwrap();
    let hot = view(&w, &server, HOT).await;
    assert_eq!(hot["state"], "active_overridden", "{hot}");
    assert_eq!(hot["last_decision"]["verdict"], "red", "{hot}");
    assert_eq!(hot["override"]["by"], json!(actors["oscar"]), "{hot}");
    assert_eq!(hot["override"]["from"], "requested", "{hot}");
    // The override stands in for an approval only while it lasts.
    assert_eq!(hot["approved"], false, "{hot}");
    assert_eq!(view(&w, &server, GAS).await["approved"], true);
    assert_eq!(hot["override"]["expires_at"], json!(at(8, 6)), "{hot}");
    assert_eq!(view(&w, &server, GAS).await["state"], "suspended_system");

    // The live feed carried every event in order, ending with the override,
    // whose re-checks turn the gas work red because of the hot work.
    let mut last = 0;
    let frame = loop {
        let frame = feed.next().await;
        let id = frame.id.unwrap();
        assert!(id > last, "{frame:?}");
        last = id;
        if frame.event.as_deref() == Some("permit_overridden") {
            break frame;
        }
    };
    assert_eq!(frame.id, Some(overridden_seq), "{frame:?}");
    assert_eq!(frame.data["permit"], "HOT", "{frame:?}");
    let rechecks = frame.data["rechecks"].as_array().unwrap();
    let gas = rechecks
        .iter()
        .find(|r| r["activity"] == "permit:GAS")
        .unwrap_or_else(|| panic!("no recheck of permit:GAS: {}", frame.data));
    assert_eq!(gas["decision"]["verdict"], "red", "{gas}");
    assert!(
        gas["decision"]["reasons"]
            .to_string()
            .contains("permit:HOT"),
        "{gas}"
    );

    // Stop the whole server; the feed ends.
    server.stop().await;
    let end = feed.next_within(Duration::from_secs(5)).await;
    assert!(matches!(end, Ok(None)), "feed must end: {end:?}");
    let demo = permo_core::SiteId::new("demo");
    let before = store.head(&demo).await.unwrap().0;
    assert_eq!(before, overridden_seq);

    // The override expires while the server is down.
    clock.set(at(8, 10));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let (stop, stopped) = oneshot::channel::<()>();
    let started = tokio::time::Instant::now();
    let task = tokio::spawn(serve_on_with(
        listener,
        w.cfg.clone(),
        w.dyn_clock(),
        EventTime::Injected,
        async {
            let _ = stopped.await;
        },
    ));
    // No request reaches the server: the log alone shows the expiry.
    loop {
        if store.head(&demo).await.unwrap().0 > before {
            break;
        }
        assert!(
            started.elapsed() < Duration::from_secs(1),
            "no startup tick within 1 s"
        );
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let events = store.read_events_page(&demo, before + 1, 10).await.unwrap();
    assert_eq!(events.len(), 1, "{events:?}");
    assert_eq!(events[0].kind, "ticked");
    let server = Server { base, stop, task };

    // A subscriber resuming from its last seq receives the expiry.
    let mut feed = client
        .stream(
            &server,
            "bob",
            &format!("/api/sites/demo/stream?from={before}"),
        )
        .await;
    let frame = feed.next().await;
    assert_eq!(frame.id, Some(before + 1), "{frame:?}");
    assert_eq!(frame.event.as_deref(), Some("ticked"), "{frame:?}");
    assert_eq!(frame.data["now"], json!(at(8, 10)), "{frame:?}");
    assert_eq!(frame.data["changed"], json!(["HOT"]), "{frame:?}");

    // The hot work is back at its origin gate (still Red, no override in
    // effect); its activity is gone, so it blocks nothing.
    let hot = view(&w, &server, HOT).await;
    assert_eq!(hot["state"], "requested", "{hot}");
    assert_eq!(hot["override"], Value::Null, "{hot}");
    assert_eq!(hot["last_decision"]["verdict"], "red", "{hot}");
    // The system suspension of the gas work is not lifted automatically.
    assert_eq!(view(&w, &server, GAS).await["state"], "suspended_system");
    // The overrides report keeps the expired override.
    let (status, report) = client
        .get(&server, "bob", "/api/sites/demo/overrides")
        .await;
    assert_eq!(status, StatusCode::OK, "{report}");
    let rows = report.as_array().unwrap();
    assert_eq!(rows.len(), 1, "{report}");
    assert_eq!(rows[0]["permit"], "HOT");
    assert_eq!(rows[0]["active"], false, "{report}");
    // Resuming the gas work is a human act, gated by a fresh check that is
    // green now that the hot work's activity is removed.
    let outcome = transition(&w, &server, "ivan", "GAS", "resume").await;
    assert_eq!(outcome, json!({"result": "state", "state": "active"}));
    server.stop().await;
}
