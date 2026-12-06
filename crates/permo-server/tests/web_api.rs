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

// ---------------------------------------------------------------------------
// Catalog and per-caller allowed actions
// ---------------------------------------------------------------------------

const HOT: &str = "facility-maintenance/hot-work";

/// Creates permit `id` of hot work held by Alice (must succeed).
async fn create_hot(w: &World, server: &common::Server, id: &str, volume: Value) {
    let (status, body) = w
        .client
        .post(
            server,
            "alice",
            "/api/sites/demo/permits",
            &json!({
                "permit": id,
                "permit_type": HOT,
                "holder": w.actors["alice"],
                "volume": volume,
                "window": window(8, 12),
            }),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    assert_eq!(body["event"]["outcome"], json!({"result": "ok"}), "{body}");
}

/// Applies transition `name` to permit `id` as `who` (must succeed).
async fn transition(w: &World, server: &common::Server, who: &str, id: &str, name: &str) {
    let (status, body) = w
        .client
        .post_signed(
            server,
            who,
            &format!("/api/sites/demo/permits/{id}/transitions"),
            &json!({"transition": {"name": name}}),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    assert_eq!(body["event"]["outcome"]["result"], "state", "{body}");
}

async fn permit_as(w: &World, server: &common::Server, who: &str, id: &str) -> Value {
    let (status, permit) = w
        .client
        .get(server, who, &format!("/api/sites/demo/permits/{id}"))
        .await;
    assert_eq!(status, StatusCode::OK, "{permit}");
    permit
}

fn strings(v: &Value) -> Vec<String> {
    v.as_array()
        .unwrap_or_else(|| panic!("not an array: {v}"))
        .iter()
        .map(|s| s.as_str().unwrap().to_string())
        .collect()
}

#[sqlx::test(migrations = "../permo-store/migrations")]
async fn catalog_lists_pack_content(_pool: PgPoolOptions, opts: PgConnectOptions) {
    let w = World::new(&opts, &["root", "alice", "carol"]).await;
    let server = w.start().await;
    w.demo_site(&server, &[("alice", "requester")]).await;

    let (status, catalog) = w
        .client
        .get(&server, "alice", "/api/sites/demo/catalog")
        .await;
    assert_eq!(status, StatusCode::OK, "{catalog}");
    assert!(catalog["seq"].as_i64().unwrap() >= 2, "{catalog}");

    let work_types = catalog["work_types"].as_array().unwrap();
    let hot = work_types
        .iter()
        .find(|t| t["id"].as_str().unwrap().ends_with("hot-work"))
        .unwrap_or_else(|| panic!("no hot work: {catalog}"));
    assert_eq!(hot["name"], "Hot work");

    let permit_types = catalog["permit_types"].as_array().unwrap();
    let hot_pt = permit_types
        .iter()
        .find(|t| t["id"] == HOT)
        .unwrap_or_else(|| panic!("no hot-work permit type: {catalog}"));
    assert_eq!(hot_pt["work_type"], hot["id"]);
    assert_eq!(hot_pt["max_duration_hours"], 12);
    assert_eq!(hot_pt["approvals"]["approve"], json!(["area-authority"]));
    assert_eq!(
        hot_pt["approvals"]["cancel"],
        json!(["area-authority", "requester"])
    );
    // Every permit type names a listed work type.
    for pt in permit_types {
        assert!(
            work_types.iter().any(|t| t["id"] == pt["work_type"]),
            "{pt}"
        );
    }

    let controls = catalog["controls"].as_array().unwrap();
    let fire_watch = controls
        .iter()
        .find(|c| c["kind"] == "fire-watch")
        .unwrap_or_else(|| panic!("no fire watch: {catalog}"));
    assert_eq!(fire_watch["confirm_role"], "fire-watch");
    assert_eq!(fire_watch["valid_for_minutes"], 240);

    let over = &catalog["override"];
    assert_eq!(over["max_minutes"], 120);
    assert!(!over["categories"].as_array().unwrap().is_empty(), "{over}");
    assert!(
        strings(&over["categories"]).contains(&"life-safety".to_string()),
        "{over}"
    );

    // Members only, like every read.
    let (status, body) = w
        .client
        .get(&server, "carol", "/api/sites/demo/catalog")
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{body}");
    assert_eq!(body["error"], "not_found");

    server.stop().await;
}

#[sqlx::test(migrations = "../permo-store/migrations")]
async fn permit_view_allowed_actions_per_caller(_pool: PgPoolOptions, opts: PgConnectOptions) {
    let w = World::new(&opts, &["root", "alice", "bob", "ivan"]).await;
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
    let office = boxed([20.0, 0.0, 4.0], [40.0, 15.0, 8.0]);
    create_hot(&w, &server, "P1", office).await;

    let (_, catalog) = w
        .client
        .get(&server, "alice", "/api/sites/demo/catalog")
        .await;
    let approvals = catalog["permit_types"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["id"] == HOT)
        .unwrap()["approvals"]
        .clone();
    // The transitions of `candidates` whose approval roles include `role`.
    let expected = |role: &str, candidates: &[&str]| -> Vec<String> {
        candidates
            .iter()
            .filter(|t| strings(&approvals[**t]).iter().any(|r| r == role))
            .map(|t| (*t).to_string())
            .collect()
    };

    // Draft: request and cancel are the valid transitions.
    let draft = ["request", "cancel"];
    for (who, role) in [
        ("alice", "requester"),
        ("bob", "area-authority"),
        ("ivan", "issuer"),
    ] {
        let p = permit_as(&w, &server, who, "P1").await;
        assert_eq!(
            strings(&p["allowed_transitions"]),
            expected(role, &draft),
            "{who}"
        );
    }

    transition(&w, &server, "alice", "P1", "request").await;
    // Requested: approve and reject.
    let requested = ["approve", "reject"];
    let bobs = strings(&permit_as(&w, &server, "bob", "P1").await["allowed_transitions"]);
    assert_eq!(bobs, expected("area-authority", &requested));
    assert!(bobs.contains(&"approve".to_string()), "{bobs:?}");
    assert!(bobs.contains(&"reject".to_string()), "{bobs:?}");
    let alices = strings(&permit_as(&w, &server, "alice", "P1").await["allowed_transitions"]);
    assert_eq!(alices, expected("requester", &requested));
    assert!(!alices.contains(&"approve".to_string()), "{alices:?}");
    assert!(!alices.contains(&"reject".to_string()), "{alices:?}");

    // The list of permits carries the same, per caller.
    let (status, list) = w
        .client
        .get(&server, "bob", "/api/sites/demo/permits")
        .await;
    assert_eq!(status, StatusCode::OK, "{list}");
    assert_eq!(strings(&list[0]["allowed_transitions"]), bobs);

    transition(&w, &server, "bob", "P1", "approve").await;
    transition(&w, &server, "ivan", "P1", "issue").await;
    // Active: the holder may also offer a handover.
    let active = ["suspend", "complete", "handover"];
    let alices = strings(&permit_as(&w, &server, "alice", "P1").await["allowed_transitions"]);
    assert_eq!(alices, expected("requester", &active));
    let ivans = strings(&permit_as(&w, &server, "ivan", "P1").await["allowed_transitions"]);
    assert_eq!(ivans, expected("issuer", &active));

    server.stop().await;
}

#[sqlx::test(migrations = "../permo-store/migrations")]
async fn can_override_only_for_override_authority(_pool: PgPoolOptions, opts: PgConnectOptions) {
    let w = World::new(&opts, &["root", "alice", "bob", "oscar"]).await;
    let server = w.start().await;
    w.trained_demo_site(
        &server,
        &[
            ("alice", "requester"),
            ("bob", "area-authority"),
            ("oscar", "override-authority"),
        ],
    )
    .await;
    let office = boxed([20.0, 0.0, 4.0], [40.0, 15.0, 8.0]);
    create_hot(&w, &server, "P1", office).await;

    // Not from draft, whoever asks.
    for who in ["alice", "bob", "oscar"] {
        let p = permit_as(&w, &server, who, "P1").await;
        assert_eq!(p["can_override"], false, "{who}: {p}");
    }
    transition(&w, &server, "alice", "P1", "request").await;
    for (who, can) in [("alice", false), ("bob", false), ("oscar", true)] {
        let p = permit_as(&w, &server, who, "P1").await;
        assert_eq!(p["can_override"], can, "{who}: {p}");
        assert_eq!(p["state"], "requested");
    }
    // Not once the window has ended.
    w.clock.set(common::at(12, 0));
    let p = permit_as(&w, &server, "oscar", "P1").await;
    assert_eq!(p["can_override"], false, "{p}");

    server.stop().await;
}

#[sqlx::test(migrations = "../permo-store/migrations")]
async fn can_confirm_lists_unconfirmed_controls_of_callers_role(
    _pool: PgPoolOptions,
    opts: PgConnectOptions,
) {
    let w = World::new(&opts, &["root", "alice", "bob", "fran"]).await;
    let server = w.start().await;
    w.trained_demo_site(
        &server,
        &[
            ("alice", "requester"),
            ("bob", "area-authority"),
            ("fran", "fire-watch"),
        ],
    )
    .await;
    // Hot work in the plant room, then hot work 5 m east of it: its
    // approval is Conditional on a fire watch.
    create_hot(&w, &server, "P1", boxed([0.0, 0.0, 4.0], [10.0, 10.0, 8.0])).await;
    transition(&w, &server, "alice", "P1", "request").await;
    transition(&w, &server, "bob", "P1", "approve").await;
    create_hot(
        &w,
        &server,
        "P2",
        boxed([15.0, 0.0, 4.0], [16.0, 10.0, 8.0]),
    )
    .await;
    transition(&w, &server, "alice", "P2", "request").await;
    transition(&w, &server, "bob", "P2", "approve").await;

    let p = permit_as(&w, &server, "fran", "P2").await;
    assert_eq!(p["last_decision"]["verdict"], "conditional", "{p}");
    assert_eq!(p["can_confirm"], json!(["fire-watch"]), "{p}");
    let p = permit_as(&w, &server, "bob", "P2").await;
    assert_eq!(p["can_confirm"], json!([]), "{p}");

    let (status, body) = w
        .client
        .post_signed(
            &server,
            "fran",
            "/api/sites/demo/permits/P2/controls",
            &json!({"control": "fire-watch"}),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    assert_eq!(body["event"]["outcome"], json!({"result": "ok"}), "{body}");
    // Confirmed and valid: nothing left to confirm.
    let p = permit_as(&w, &server, "fran", "P2").await;
    assert_eq!(p["can_confirm"], json!([]), "{p}");

    server.stop().await;
}

#[sqlx::test(migrations = "../permo-store/migrations")]
async fn openapi_documents_catalog_and_allowed_actions(
    _pool: PgPoolOptions,
    opts: PgConnectOptions,
) {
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

    let op = &doc["paths"]["/api/sites/{site}/catalog"]["get"];
    assert!(op.is_object(), "GET /catalog missing");
    assert_eq!(op["security"], json!([{"bearer": []}]));
    assert!(op["responses"]["404"].is_object(), "404 undocumented");
    assert_eq!(
        op["responses"]["200"]["content"]["application/json"]["schema"]["$ref"],
        "#/components/schemas/CatalogView"
    );
    let schemas = &doc["components"]["schemas"];
    for field in ["seq", "work_types", "permit_types", "controls", "override"] {
        assert!(
            schemas["CatalogView"]["properties"][field].is_object(),
            "CatalogView.{field}: {}",
            schemas["CatalogView"]
        );
    }
    for field in ["allowed_transitions", "can_override", "can_confirm"] {
        assert!(
            schemas["PermitView"]["properties"][field].is_object(),
            "PermitView.{field}: {}",
            schemas["PermitView"]
        );
    }

    server.stop().await;
}

// ---------------------------------------------------------------------------
// The web UI's static files and sign-out
// ---------------------------------------------------------------------------

const CSP: &str = "default-src 'self'; img-src 'self' data:; style-src 'self' 'unsafe-inline'; connect-src 'self'; frame-ancestors 'none'; base-uri 'none'";
const INDEX: &str = "<!doctype html><title>Permo</title><div id=app></div>";
const ASSET: &str = "console.log('permo');";

/// A fresh built-web-app directory: `index.html` and one hashed asset.
/// Removed on drop.
struct WebRoot(std::path::PathBuf);

impl WebRoot {
    fn new(name: &str) -> WebRoot {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir =
            std::env::temp_dir().join(format!("permo-web-{name}-{}-{nanos}", std::process::id()));
        std::fs::create_dir_all(dir.join("assets")).unwrap();
        std::fs::write(dir.join("index.html"), INDEX).unwrap();
        std::fs::write(dir.join("assets/app-abc123.js"), ASSET).unwrap();
        WebRoot(dir)
    }
}

impl Drop for WebRoot {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Starts a server serving `web` (or no web root at all).
async fn start_with_web(w: &World, web: Option<&WebRoot>) -> common::Server {
    let mut cfg = w.cfg.clone();
    cfg.web_root = web.map(|web| web.0.clone());
    common::Server::start(&cfg, w.dyn_clock(), &w.client.http).await
}

/// Status, `Cache-Control`, `Content-Security-Policy` and body of a GET.
async fn fetch(
    w: &World,
    server: &common::Server,
    path: &str,
) -> (StatusCode, String, String, String) {
    let resp = w
        .client
        .http
        .get(format!("{}{path}", server.base))
        .send()
        .await
        .unwrap();
    let header = |name: &str| {
        resp.headers()
            .get(name)
            .map(|v| v.to_str().unwrap().to_string())
            .unwrap_or_default()
    };
    let (cache, csp) = (header("cache-control"), header("content-security-policy"));
    let status = resp.status();
    (status, cache, csp, resp.text().await.unwrap())
}

#[sqlx::test(migrations = "../permo-store/migrations")]
async fn web_root_serves_index_and_assets(_pool: PgPoolOptions, opts: PgConnectOptions) {
    let w = World::new(&opts, &["root"]).await;
    let web = WebRoot::new("serves");
    let server = start_with_web(&w, Some(&web)).await;

    for path in ["/", "/index.html"] {
        let (status, cache, csp, body) = fetch(&w, &server, path).await;
        assert_eq!(status, StatusCode::OK, "{path}");
        assert_eq!(body, INDEX, "{path}");
        assert_eq!(cache, "no-cache", "{path}");
        assert_eq!(csp, CSP, "{path}");
    }
    let (status, cache, csp, body) = fetch(&w, &server, "/assets/app-abc123.js").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, ASSET);
    assert_eq!(cache, "public, max-age=31536000, immutable");
    assert_eq!(csp, CSP);

    server.stop().await;
}

#[sqlx::test(migrations = "../permo-store/migrations")]
async fn spa_fallback_for_client_routes(_pool: PgPoolOptions, opts: PgConnectOptions) {
    let w = World::new(&opts, &["root"]).await;
    let web = WebRoot::new("spa");
    let server = start_with_web(&w, Some(&web)).await;

    for path in ["/sites/demo/map", "/sites/demo/permits/p-1", "/login"] {
        let (status, cache, csp, body) = fetch(&w, &server, path).await;
        assert_eq!(status, StatusCode::OK, "{path}");
        assert_eq!(body, INDEX, "{path}");
        assert_eq!(cache, "no-cache", "{path}");
        assert_eq!(csp, CSP, "{path}");
    }
    // A missing hashed asset is a 404, never index.html cached for a year.
    let (status, cache, _, body) = fetch(&w, &server, "/assets/app-gone99.js").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert!(!cache.contains("immutable"), "{cache}");
    let body: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(body["error"], "not_found");
    // Only GET and HEAD are served.
    let resp = w
        .client
        .http
        .post(format!("{}/sites/demo/map", server.base))
        .send()
        .await
        .unwrap();
    let (status, body) = common::json_of(resp).await;
    assert_eq!(status, StatusCode::METHOD_NOT_ALLOWED, "{body}");
    assert_eq!(body["error"], "method_not_allowed");

    server.stop().await;
}

#[sqlx::test(migrations = "../permo-store/migrations")]
async fn api_404_stays_json_with_web_root(_pool: PgPoolOptions, opts: PgConnectOptions) {
    let w = World::new(&opts, &["root"]).await;
    let web = WebRoot::new("api404");
    let server = start_with_web(&w, Some(&web)).await;

    for path in ["/api/nope", "/api", "/api/", "/api/sites/demo/nope"] {
        let resp = w
            .client
            .http
            .get(format!("{}{path}", server.base))
            .send()
            .await
            .unwrap();
        let (status, body) = common::json_of(resp).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{path}: {body}");
        assert_eq!(body["error"], "not_found", "{path}");
    }
    // The API itself is unchanged.
    let (status, me) = w.client.get(&server, "root", "/api/whoami").await;
    assert_eq!(status, StatusCode::OK, "{me}");
    // An unknown method on an API route stays a JSON 405.
    let resp = w
        .client
        .http
        .put(format!("{}/api/whoami", server.base))
        .send()
        .await
        .unwrap();
    let (status, body) = common::json_of(resp).await;
    assert_eq!(status, StatusCode::METHOD_NOT_ALLOWED, "{body}");

    server.stop().await;
}

#[sqlx::test(migrations = "../permo-store/migrations")]
async fn no_web_root_keeps_api_only(_pool: PgPoolOptions, opts: PgConnectOptions) {
    let w = World::new(&opts, &["root"]).await;
    let server = start_with_web(&w, None).await;

    for path in [
        "/",
        "/index.html",
        "/sites/demo/map",
        "/assets/app-abc123.js",
    ] {
        let (status, _, csp, body) = fetch(&w, &server, path).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{path}");
        assert_eq!(csp, "", "{path}");
        let body: Value = serde_json::from_str(&body).unwrap();
        assert_eq!(body["error"], "not_found", "{path}");
    }

    server.stop().await;
}

#[sqlx::test(migrations = "../permo-store/migrations")]
async fn sign_out_revokes_token(_pool: PgPoolOptions, opts: PgConnectOptions) {
    let w = World::new(&opts, &["root", "alice"]).await;
    let server = start_with_web(&w, None).await;
    // A second session of alice's, which signing out the first leaves alone.
    let resp = w
        .client
        .http
        .post(format!("{}/api/auth/token", server.base))
        .header(reqwest::header::CONTENT_TYPE, "application/json")
        .body(
            json!({"username": "alice", "password": common::PASSWORD, "label": "browser"})
                .to_string(),
        )
        .send()
        .await
        .unwrap();
    let (status, issued) = common::json_of(resp).await;
    assert_eq!(status, StatusCode::CREATED, "{issued}");
    let other = issued["token"].as_str().unwrap().to_string();

    let sign_out = |token: String| {
        let http = w.client.http.clone();
        let url = format!("{}/api/auth/sign-out", server.base);
        async move { http.post(url).bearer_auth(token).send().await.unwrap() }
    };
    let resp = sign_out(w.client.tokens["alice"].clone()).await;
    assert_eq!(resp.status(), StatusCode::NO_CONTENT);
    assert!(resp.text().await.unwrap().is_empty());

    // The presenting token no longer authenticates, anywhere.
    let (status, body) = w.client.get(&server, "alice", "/api/whoami").await;
    assert_eq!(status, StatusCode::UNAUTHORIZED, "{body}");
    let resp = sign_out(w.client.tokens["alice"].clone()).await;
    assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
    // Without a token: 401.
    let resp = w
        .client
        .http
        .post(format!("{}/api/auth/sign-out", server.base))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);

    // Other tokens are untouched.
    let resp = w
        .client
        .http
        .get(format!("{}/api/whoami", server.base))
        .bearer_auth(&other)
        .send()
        .await
        .unwrap();
    let (status, me) = common::json_of(resp).await;
    assert_eq!(status, StatusCode::OK, "{me}");
    assert_eq!(me["actor"], w.actors["alice"].as_str());
    let (status, _) = w.client.get(&server, "root", "/api/whoami").await;
    assert_eq!(status, StatusCode::OK);

    server.stop().await;
}
