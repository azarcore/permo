#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

//! End to end over a real server: HTTP on an ephemeral port, the live
//! stream, and a restart of the whole server against the same database.

mod common;

use std::time::Duration;

use common::{World, at, boxed, window};
use permo_server::{EventTime, serve_on_with};
use reqwest::StatusCode;
use serde_json::json;
use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use tokio::sync::oneshot;

#[sqlx::test(migrations = "../permo-store/migrations")]
async fn sr_srv_001_end_to_end_suspension_reaches_live_feed(
    _pool: PgPoolOptions,
    opts: PgConnectOptions,
) {
    // Accounts, tokens and the pack go in through the store; everything
    // else goes through HTTP.
    let w = World::new(&opts, &["root", "alice", "bob", "ivan"]).await;
    let (actors, client, clock) = (&w.actors, &w.client, &w.clock);

    let server = w.start().await;

    // The site, created over HTTP, with its staff (and their training);
    // `staffed` is its seq so far.
    let staffed = w
        .trained_demo_site(
            &server,
            &[
                ("alice", "requester"),
                ("bob", "area-authority"),
                ("ivan", "issuer"),
            ],
        )
        .await;

    // The hot-work holder subscribes to the live feed.
    let mut feed = client
        .stream(&server, "alice", "/api/sites/demo/stream")
        .await;

    // Hot work in the level 2 office, taken to Active.
    let office = boxed([22.0, 2.0, 4.0], [30.0, 10.0, 8.0]);
    let (status, body) = client
        .post(
            &server,
            "alice",
            "/api/sites/demo/permits",
            &json!({
                "permit": "hot",
                "permit_type": "facility-maintenance/hot-work",
                "holder": actors["alice"],
                "volume": office,
                "window": window(8, 16),
            }),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    assert_eq!(body["event"]["outcome"], json!({"result": "ok"}), "{body}");
    let transition = |who: &'static str, name: &'static str| {
        let (client, server) = (&client, &server);
        async move {
            client
                .post_signed(
                    server,
                    who,
                    "/api/sites/demo/permits/hot/transitions",
                    &json!({"transition": {"name": name}}),
                )
                .await
        }
    };
    for (who, name, state) in [
        ("alice", "request", "requested"),
        ("bob", "approve", "approved"),
    ] {
        let (status, body) = transition(who, name).await;
        assert_eq!(status, StatusCode::CREATED, "{body}");
        assert_eq!(
            body["event"]["outcome"],
            json!({"result": "state", "state": state}),
            "{body}"
        );
    }
    clock.set(at(8, 0));
    let (status, body) = transition("ivan", "issue").await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    assert_eq!(
        body["event"]["outcome"],
        json!({"result": "state", "state": "active"}),
        "{body}"
    );
    let (status, view) = client
        .get(&server, "alice", "/api/sites/demo/permits/hot")
        .await;
    assert_eq!(status, StatusCode::OK, "{view}");
    assert_eq!(view["state"], "active", "{view}");

    // The live feed carried each of those, in order.
    for (seq, kind) in [
        (staffed + 1, "permit_created"),
        (staffed + 2, "permit_transitioned"),
        (staffed + 3, "permit_transitioned"),
        (staffed + 4, "permit_transitioned"),
    ] {
        let frame = feed.next().await;
        assert_eq!(
            (frame.id, frame.event.as_deref()),
            (Some(seq), Some(kind)),
            "{frame:?}"
        );
    }

    // The area authority closes an area over the active hot work.
    clock.set(at(9, 0));
    let (status, body) = client
        .post(
            &server,
            "bob",
            "/api/sites/demo/areas",
            &json!({
                "area": "office-closure",
                "label": "spill",
                "volume": boxed([20.0, 0.0, 4.0], [40.0, 15.0, 8.0]),
                "window": window(9, 12),
            }),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    assert_eq!(body["seq"], staffed + 5, "{body}");
    assert_eq!(body["event"]["outcome"], json!({"result": "ok"}), "{body}");

    // The subscriber receives the closure with the hot work re-checked red.
    let frame = feed.next().await;
    assert_eq!(frame.id, Some(staffed + 5), "{frame:?}");
    assert_eq!(frame.event.as_deref(), Some("area_closed"), "{frame:?}");
    assert_eq!(frame.data["kind"], "area_closed");
    assert_eq!(frame.data["by"], json!(actors["bob"]));
    let rechecks = frame.data["rechecks"].as_array().unwrap();
    let hot = rechecks
        .iter()
        .find(|r| r["activity"] == "permit:hot")
        .unwrap_or_else(|| panic!("no recheck of permit:hot: {}", frame.data));
    assert_eq!(hot["decision"]["verdict"], "red", "{hot}");

    // The state endpoint shows the system suspension.
    let (status, view) = client
        .get(&server, "alice", "/api/sites/demo/permits/hot")
        .await;
    assert_eq!(status, StatusCode::OK, "{view}");
    assert_eq!(view["state"], "suspended_system", "{view}");

    // Stop the whole server: the live feed ends, `serve_on` returns.
    server.stop().await;
    let end = feed.next_within(Duration::from_secs(5)).await;
    assert!(matches!(end, Ok(None)), "feed must end: {end:?}");

    // A new incarnation on a new port against the same database: the site
    // is reopened from the log and the permit is still suspended.
    let server = w.start().await;
    let (status, view) = client
        .get(&server, "alice", "/api/sites/demo/permits/hot")
        .await;
    assert_eq!(status, StatusCode::OK, "{view}");
    assert_eq!(view["state"], "suspended_system", "{view}");
    assert_eq!(view["holder"], json!(actors["alice"]), "{view}");
    let (status, site) = client.get(&server, "alice", "/api/sites/demo").await;
    assert_eq!(status, StatusCode::OK, "{site}");
    assert_eq!(site["seq"], staffed + 5, "{site}");
    server.stop().await;
}

/// An active permit's window ends while the whole server is down: when the
/// server starts again, the site is opened at startup and its first tick
/// records the expiry within a second — no client request involved — and a
/// subscriber resuming from the last seq it saw receives it.
#[sqlx::test(migrations = "../permo-store/migrations")]
async fn sr_srv_007_startup_tick_applies_expiries(_pool: PgPoolOptions, opts: PgConnectOptions) {
    let w = World::new(&opts, &["root", "alice", "bob", "ivan"]).await;
    let (store, client, clock) = (&w.store, &w.client, &w.clock);
    let actors = &w.actors;

    let server = w.start().await;
    w.trained_demo_site(
        &server,
        &[
            ("alice", "requester"),
            ("bob", "area-authority"),
            ("ivan", "issuer"),
        ],
    )
    .await;
    let (status, body) = client
        .post(
            &server,
            "alice",
            "/api/sites/demo/permits",
            &json!({
                "permit": "hot",
                "permit_type": "facility-maintenance/hot-work",
                "holder": actors["alice"],
                "volume": boxed([22.0, 2.0, 4.0], [30.0, 10.0, 8.0]),
                "window": window(8, 10),
            }),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    for (who, name, at_time) in [
        ("alice", "request", at(7, 0)),
        ("bob", "approve", at(7, 0)),
        ("ivan", "issue", at(8, 0)),
    ] {
        clock.set(at_time);
        let (status, body) = client
            .post_signed(
                &server,
                who,
                "/api/sites/demo/permits/hot/transitions",
                &json!({"transition": {"name": name}}),
            )
            .await;
        assert_eq!(status, StatusCode::CREATED, "{body}");
    }
    let (_, view) = client
        .get(&server, "alice", "/api/sites/demo/permits/hot")
        .await;
    assert_eq!(view["state"], "active", "{view}");
    server.stop().await;
    let demo = permo_core::SiteId::new("demo");
    let before = store.head(&demo).await.unwrap().0;

    // The permit window ends while the server is down.
    clock.set(at(10, 0));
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
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].kind, "ticked");
    let server = common::Server { base, stop, task };
    let mut feed = client
        .stream(
            &server,
            "alice",
            &format!("/api/sites/demo/stream?from={before}"),
        )
        .await;
    let frame = feed.next().await;
    assert_eq!(frame.id, Some(before + 1), "{frame:?}");
    assert_eq!(frame.event.as_deref(), Some("ticked"), "{frame:?}");
    assert_eq!(frame.data["changed"], json!(["hot"]), "{frame:?}");
    let (_, view) = client
        .get(&server, "alice", "/api/sites/demo/permits/hot")
        .await;
    assert_eq!(view["state"], "expired", "{view}");
    server.stop().await;
}
