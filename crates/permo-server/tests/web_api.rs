#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

//! The read endpoints the web UI is built on: the site model, the closed
//! areas and the members, over a real server.

mod common;

use common::{World, at, boxed, window};
use reqwest::StatusCode;
use serde_json::{Value, json};
use sqlx::postgres::{PgConnectOptions, PgPoolOptions};

#[sqlx::test(migrations = "../permo-store/migrations")]
async fn model_lists_spaces_with_shapes(_pool: PgPoolOptions, opts: PgConnectOptions) {
    let w = World::new(&opts, &["root", "alice"]).await;
    let server = w.start().await;
    w.demo_site(&server, &[("alice", "requester")]).await;

    let (status, model) = w
        .client
        .get(&server, "alice", "/api/sites/demo/model")
        .await;
    assert_eq!(status, StatusCode::OK, "{model}");
    assert_eq!(model["site"], "demo");
    assert_eq!(model["name"], "Demo building");
    assert!(model["seq"].as_i64().unwrap() >= 2, "{model}");

    let spaces = model["spaces"].as_array().unwrap();
    let ids: Vec<&str> = spaces.iter().map(|s| s["id"].as_str().unwrap()).collect();
    let mut sorted = ids.clone();
    sorted.sort_unstable();
    assert_eq!(ids, sorted, "spaces in id order");
    let space = |id: &str| spaces.iter().find(|s| s["id"] == id).unwrap().clone();

    assert_eq!(
        space("L2-plant-room"),
        json!({
            "id": "L2-plant-room",
            "name": "Level 2 plant room",
            "parent": "L2",
            "level": false,
            "tags": [],
            "shape": boxed([0.0, 0.0, 4.0], [10.0, 10.0, 8.0]),
        })
    );
    let l2 = space("L2");
    assert_eq!(l2["level"], true);
    assert_eq!(l2["parent"], "building");
    assert_eq!(space("building")["parent"], Value::Null);
    let roof = space("L3-roof-access");
    assert_eq!(roof["shape"]["type"], "cylinder");
    assert_eq!(roof["shape"]["radius"], 3.0);

    server.stop().await;
}

#[sqlx::test(migrations = "../permo-store/migrations")]
async fn model_404_for_non_member(_pool: PgPoolOptions, opts: PgConnectOptions) {
    let w = World::new(&opts, &["root", "carol"]).await;
    let server = w.start().await;
    w.demo_site(&server, &[]).await;

    let (status, body) = w
        .client
        .get(&server, "carol", "/api/sites/demo/model")
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{body}");
    assert_eq!(body["error"], "not_found");
    // The same answer as a site that does not exist.
    let (status, unknown) = w
        .client
        .get(&server, "carol", "/api/sites/nowhere/model")
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(unknown, body);
    // Areas likewise.
    let (status, _) = w
        .client
        .get(&server, "carol", "/api/sites/demo/areas")
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    server.stop().await;
}

#[sqlx::test(migrations = "../permo-store/migrations")]
async fn areas_lists_closed_and_drops_reopened(_pool: PgPoolOptions, opts: PgConnectOptions) {
    let w = World::new(&opts, &["root", "alice", "bob"]).await;
    let server = w.start().await;
    w.demo_site(
        &server,
        &[("alice", "requester"), ("bob", "area-authority")],
    )
    .await;

    let (status, areas) = w
        .client
        .get(&server, "alice", "/api/sites/demo/areas")
        .await;
    assert_eq!(status, StatusCode::OK, "{areas}");
    assert_eq!(areas, json!([]));

    let volume = boxed([0.0, 0.0, 0.0], [10.0, 10.0, 4.0]);
    let (status, body) = w
        .client
        .post(
            &server,
            "bob",
            "/api/sites/demo/areas",
            &json!({
                "area": "EVAC-1",
                "label": "evacuation drill",
                "volume": volume,
                "window": window(7, 12),
            }),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    assert_eq!(body["event"]["outcome"], json!({"result": "ok"}), "{body}");

    let (status, areas) = w
        .client
        .get(&server, "alice", "/api/sites/demo/areas")
        .await;
    assert_eq!(status, StatusCode::OK, "{areas}");
    assert_eq!(
        areas,
        json!([{
            "area": "EVAC-1",
            "label": "evacuation drill",
            "volume": volume,
            "window": {"start": at(7, 0), "end": at(12, 0)},
        }])
    );

    let (status, body) = w
        .client
        .delete(&server, "bob", "/api/sites/demo/areas/EVAC-1")
        .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    assert_eq!(body["event"]["outcome"], json!({"result": "ok"}), "{body}");

    let (status, areas) = w
        .client
        .get(&server, "alice", "/api/sites/demo/areas")
        .await;
    assert_eq!(status, StatusCode::OK, "{areas}");
    assert_eq!(areas, json!([]));

    server.stop().await;
}

#[sqlx::test(migrations = "../permo-store/migrations")]
async fn members_lists_roles_and_names(_pool: PgPoolOptions, opts: PgConnectOptions) {
    let w = World::new(&opts, &["root", "alice", "bob", "carol", "dave", "erin"]).await;
    let server = w.start().await;
    w.demo_site(
        &server,
        &[
            ("alice", "requester"),
            ("bob", "area-authority"),
            ("bob", "issuer"),
            ("dave", "requester"),
            ("erin", "requester"),
        ],
    )
    .await;
    // An actor registered without a name, holding a role.
    let nameless = w.store.create_actor(None, None, at(6, 0)).await.unwrap();
    let (status, body) = w
        .client
        .post(
            &server,
            "root",
            "/api/sites/demo/roles",
            &json!({"actor": nameless, "role": "requester"}),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    // Erin loses her only role; Dave is erased (his role stays).
    let (status, body) = w
        .client
        .delete(
            &server,
            "root",
            &format!("/api/sites/demo/roles/{}/requester", w.actors["erin"]),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    assert_eq!(body["event"]["outcome"], json!({"result": "ok"}), "{body}");
    w.store
        .erase_actor(&w.actors["dave"], at(6, 30))
        .await
        .unwrap();

    let (status, members) = w
        .client
        .get(&server, "alice", "/api/sites/demo/members")
        .await;
    assert_eq!(status, StatusCode::OK, "{members}");

    let mut expected = vec![
        (
            w.actors["root"].as_str().to_string(),
            json!("root"),
            json!(["site-admin"]),
        ),
        (
            w.actors["alice"].as_str().to_string(),
            json!("alice"),
            json!(["requester"]),
        ),
        (
            w.actors["bob"].as_str().to_string(),
            json!("bob"),
            json!(["area-authority", "issuer"]),
        ),
        (
            w.actors["dave"].as_str().to_string(),
            Value::Null,
            json!(["requester"]),
        ),
        (
            nameless.as_str().to_string(),
            Value::Null,
            json!(["requester"]),
        ),
    ];
    expected.sort_by(|a, b| a.0.cmp(&b.0));
    let expected: Vec<Value> = expected
        .into_iter()
        .map(|(actor, name, roles)| json!({"actor": actor, "name": name, "roles": roles}))
        .collect();
    assert_eq!(members, Value::Array(expected));

    server.stop().await;
}

#[sqlx::test(migrations = "../permo-store/migrations")]
async fn members_404_for_non_member(_pool: PgPoolOptions, opts: PgConnectOptions) {
    let w = World::new(&opts, &["root", "carol"]).await;
    let server = w.start().await;
    w.demo_site(&server, &[]).await;

    let (status, body) = w
        .client
        .get(&server, "carol", "/api/sites/demo/members")
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{body}");
    assert_eq!(body["error"], "not_found");

    server.stop().await;
}

#[sqlx::test(migrations = "../permo-store/migrations")]
async fn openapi_documents_web_reads(_pool: PgPoolOptions, opts: PgConnectOptions) {
    let w = World::new(&opts, &[]).await;
    let server = w.start().await;
    let resp = w
        .client
        .http
        .get(format!("{}/api/openapi.json", server.base))
        .send()
        .await
        .unwrap();
    let (status, doc) = common::json_of(resp).await;
    assert_eq!(status, StatusCode::OK);

    for (path, body_ref) in [
        (
            "/api/sites/{site}/model",
            "#/components/schemas/SiteModelView",
        ),
        ("/api/sites/{site}/areas", "#/components/schemas/AreaView"),
        (
            "/api/sites/{site}/members",
            "#/components/schemas/MemberView",
        ),
    ] {
        let op = &doc["paths"][path]["get"];
        assert!(op.is_object(), "GET {path} missing");
        assert_eq!(op["security"], json!([{"bearer": []}]), "{path}");
        assert!(
            op["responses"]["404"].is_object(),
            "{path}: 404 undocumented"
        );
        let schema = &op["responses"]["200"]["content"]["application/json"]["schema"];
        assert!(
            schema["$ref"] == body_ref || schema["items"]["$ref"] == body_ref,
            "{path}: {schema}"
        );
    }
    let schemas = &doc["components"]["schemas"];
    for (schema, fields) in [
        ("SiteModelView", &["site", "name", "seq", "spaces"][..]),
        (
            "SpaceView",
            &["id", "name", "parent", "level", "tags", "shape"][..],
        ),
        ("AreaView", &["area", "label", "volume", "window"][..]),
        ("MemberView", &["actor", "name", "roles"][..]),
    ] {
        for field in fields {
            assert!(
                schemas[schema]["properties"][field].is_object(),
                "{schema}.{field}: {}",
                schemas[schema]
            );
        }
    }

    server.stop().await;
}
