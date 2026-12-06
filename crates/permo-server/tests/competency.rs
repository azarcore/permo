#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

//! The people and training API over a real server (competency design
//! §5.2–§6): recording and withdrawing training, what the people view and
//! the permit view say, the refusals and their courses, the erasable
//! certificate and reason texts (ruling C9: salted hashes in the log), and
//! the pack activation preview.

mod common;

use common::{Server, World, at, boxed, window};
use permo_core::SiteId;
use permo_store::training::salted_hash;
use reqwest::StatusCode;
use serde_json::{Value, json};
use sqlx::Row;
use sqlx::postgres::{PgConnectOptions, PgPoolOptions};

const SITE: &str = "/api/sites/demo";
const NAMES: &[&str] = &["root", "alice", "bob", "gus", "oscar", "cara", "mallory"];

fn grants() -> [(&'static str, &'static str); 5] {
    [
        ("alice", "requester"),
        ("bob", "area-authority"),
        ("gus", "gas-tester"),
        ("oscar", "override-authority"),
        ("cara", "competency-assessor"),
    ]
}

fn pass() -> Value {
    json!({"o2": "20.9", "lel": "0", "h2s": "0", "co": "0"})
}

/// A signed POST recorded (`201`); returns the whole response.
async fn signed(w: &World, server: &Server, who: &str, path: &str, body: Value) -> Value {
    let (status, resp) = w.client.post_signed(server, who, path, &body).await;
    assert_eq!(status, StatusCode::CREATED, "{path}: {resp}");
    resp
}

/// `cara` records `course` for `who`, which must be accepted; the record id.
async fn record(
    w: &World,
    server: &Server,
    who: &str,
    course: &str,
    passed_on: &str,
    expires_on: Value,
    certificate: &str,
) -> String {
    let resp = signed(
        w,
        server,
        "cara",
        &format!("{SITE}/training"),
        json!({
            "actor": w.actors[who],
            "course": course,
            "passed_on": passed_on,
            "expires_on": expires_on,
            "certificate": certificate,
        }),
    )
    .await;
    assert_eq!(resp["event"]["outcome"], json!({"result": "ok"}), "{resp}");
    assert_eq!(resp["event"]["kind"], "training_recorded");
    assert!(resp.get("refusal").is_none(), "{resp}");
    resp["event"]["record"].as_str().unwrap().to_string()
}

async fn withdraw(w: &World, server: &Server, who: &str, record: &str, reason: &str) -> Value {
    signed(
        w,
        server,
        who,
        &format!("{SITE}/training/{record}/withdraw"),
        json!({"reason": reason}),
    )
    .await
}

async fn get(w: &World, server: &Server, who: &str, path: &str) -> Value {
    let (status, body) = w.client.get(server, who, path).await;
    assert_eq!(status, StatusCode::OK, "{path}: {body}");
    body
}

fn person<'a>(view: &'a Value, actor: &Value) -> &'a Value {
    view["people"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| &p["actor"] == actor)
        .unwrap_or_else(|| panic!("no person {actor} in {view}"))
}

fn role<'a>(person: &'a Value, id: &str) -> &'a Value {
    person["roles"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["role"] == id)
        .unwrap_or_else(|| panic!("no role {id} in {person}"))
}

fn training<'a>(person: &'a Value, id: &str) -> &'a Value {
    person["training"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["id"] == id)
        .unwrap_or_else(|| panic!("no record {id} in {person}"))
}

/// `alice` creates hot-work permit `id` (holder alice, 08:00–16:00).
async fn create_hot_work(w: &World, server: &Server, id: &str) {
    let (status, resp) = w
        .client
        .post(
            server,
            "alice",
            &format!("{SITE}/permits"),
            &json!({
                "permit": id,
                "permit_type": "facility-maintenance/hot-work",
                "holder": w.actors["alice"],
                "volume": boxed([20.0, 0.0, 4.0], [21.0, 10.0, 8.0]),
                "window": window(8, 16),
                "systems": [],
            }),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{resp}");
    assert_eq!(resp["event"]["outcome"], json!({"result": "ok"}), "{resp}");
}

async fn request(w: &World, server: &Server, id: &str) -> Value {
    signed(
        w,
        server,
        "alice",
        &format!("{SITE}/permits/{id}/transitions"),
        json!({"transition": {"name": "request"}}),
    )
    .await
}

/// The raw stored content of every event of site `demo`, as one string.
async fn raw_log(opts: &PgConnectOptions) -> String {
    let pool = PgPoolOptions::new()
        .connect_with(opts.clone())
        .await
        .unwrap();
    let rows = sqlx::query("SELECT payload FROM events WHERE site_id = 'demo' ORDER BY seq")
        .fetch_all(&pool)
        .await
        .unwrap();
    rows.iter()
        .map(|r| r.try_get::<String, _>("payload").unwrap())
        .collect::<Vec<_>>()
        .join("\n")
}

/// The training text row of `record` (certificate, certificate salt,
/// reason, reason salt), or `None` when there is none.
async fn text_row(opts: &PgConnectOptions, record: &str) -> Option<[Option<String>; 4]> {
    let pool = PgPoolOptions::new()
        .connect_with(opts.clone())
        .await
        .unwrap();
    sqlx::query(
        "SELECT certificate, certificate_salt, withdrawal_reason, reason_salt \
         FROM training_texts WHERE site_id = 'demo' AND record_id = $1",
    )
    .bind(record)
    .fetch_optional(&pool)
    .await
    .unwrap()
    .map(|r| {
        [
            r.try_get("certificate").unwrap(),
            r.try_get("certificate_salt").unwrap(),
            r.try_get("withdrawal_reason").unwrap(),
            r.try_get("reason_salt").unwrap(),
        ]
    })
}

async fn text_rows(opts: &PgConnectOptions) -> i64 {
    let pool = PgPoolOptions::new()
        .connect_with(opts.clone())
        .await
        .unwrap();
    let (n,): (i64,) = sqlx::query_as("SELECT count(*) FROM training_texts")
        .fetch_one(&pool)
        .await
        .unwrap();
    n
}

/// Training is recorded and withdrawn over HTTP by the competency
/// assessor; the people view shows each person's roles (usable or not, and
/// the missing courses) and records (current, expiring, expired,
/// withdrawn); refusals name the courses; the permit view explains an
/// override refused for the holder's training; the live feed carries the
/// training events.
#[sqlx::test(migrations = "../permo-store/migrations")]
async fn sr_cmp_010_training_lifecycle_over_http(_pool: PgPoolOptions, opts: PgConnectOptions) {
    let w = World::new(&opts, NAMES).await;
    let server = w.start().await;
    w.demo_site(&server, &grants()).await;
    let mut feed = w
        .client
        .stream(&server, "bob", &format!("{SITE}/stream"))
        .await;

    // An outsider cannot tell the site exists.
    let (status, body) = w
        .client
        .get(&server, "mallory", &format!("{SITE}/people"))
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{body}");

    // Nobody is trained yet: every role with requirements is unusable.
    let view = get(&w, &server, "alice", &format!("{SITE}/people")).await;
    let courses: Vec<&str> = view["courses"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["id"].as_str().unwrap())
        .collect();
    assert_eq!(
        courses,
        [
            "confined-space-entry",
            "fire-watch",
            "gas-testing",
            "hot-work",
            "isolation-authorisation",
            "permit-issuer",
        ]
    );
    assert_eq!(
        view["courses"][2],
        json!({"id": "gas-testing", "name": "Gas testing", "valid_for_months": 36})
    );
    let gus = person(&view, &json!(w.actors["gus"]));
    assert_eq!(gus["name"], "gus");
    assert_eq!(
        role(gus, "gas-tester"),
        &json!({"role": "gas-tester", "usable": false, "missing": ["gas-testing"]})
    );
    assert_eq!(gus["training"], json!([]));
    assert_eq!(
        role(person(&view, &json!(w.actors["bob"])), "area-authority"),
        &json!({"role": "area-authority", "usable": true, "missing": []})
    );
    let root = person(&view, &json!(w.actors["root"]));
    assert_eq!(
        root["roles"],
        json!([{"role": "site-admin", "usable": true, "missing": []}])
    );

    // An untrained gas tester's pass is refused, naming role and course.
    let refused = signed(
        &w,
        &server,
        "gus",
        &format!("{SITE}/gas-tests"),
        json!({"space": "L2-plant-room", "readings": pass(), "instrument": "PID-7"}),
    )
    .await;
    assert_eq!(
        refused["event"]["outcome"],
        json!({"result": "error", "error": "TrainingNotCurrent"}),
        "{refused}"
    );
    assert_eq!(
        refused["refusal"],
        json!({"error": "TrainingNotCurrent", "role": "gas-tester", "courses": ["gas-testing"]})
    );

    // An untrained holder's request is refused, naming the course.
    create_hot_work(&w, &server, "HOT").await;
    let refused = request(&w, &server, "HOT").await;
    assert_eq!(
        refused["event"]["outcome"],
        json!({"result": "error", "error": "HolderTrainingNotCurrent"}),
        "{refused}"
    );
    assert_eq!(
        refused["refusal"],
        json!({"error": "HolderTrainingNotCurrent", "role": null, "courses": ["hot-work"]})
    );

    // The assessor records gus's gas testing; the feed carries it.
    let gt = record(
        &w,
        &server,
        "gus",
        "gas-testing",
        "2026-10-01",
        Value::Null,
        "GT-4471",
    )
    .await;
    assert_eq!(gt, "TR-1");
    loop {
        let frame = feed.next().await;
        if frame.event.as_deref() == Some("training_recorded") {
            assert_eq!(frame.data["record"], "TR-1");
            assert_eq!(frame.data["actor"], json!(w.actors["gus"]));
            break;
        }
    }
    let ok = signed(
        &w,
        &server,
        "gus",
        &format!("{SITE}/gas-tests"),
        json!({"space": "L2-plant-room", "readings": pass(), "instrument": "PID-7"}),
    )
    .await;
    assert_eq!(ok["event"]["outcome"], json!({"result": "ok"}), "{ok}");
    assert!(ok.get("refusal").is_none(), "{ok}");

    // Alice: a hot-work pass expiring within 30 days, an expired one.
    let hot = record(
        &w,
        &server,
        "alice",
        "hot-work",
        "2026-11-01",
        json!("2026-12-20"),
        "HW-1",
    )
    .await;
    let old = record(
        &w,
        &server,
        "alice",
        "fire-watch",
        "2023-01-01",
        json!("2023-06-30"),
        "FW-0",
    )
    .await;
    let view = get(&w, &server, "cara", &format!("{SITE}/people")).await;
    let gus = person(&view, &json!(w.actors["gus"]));
    assert_eq!(
        role(gus, "gas-tester"),
        &json!({"role": "gas-tester", "usable": true, "missing": []})
    );
    assert_eq!(
        training(gus, "TR-1"),
        &json!({
            "id": "TR-1",
            "course": "gas-testing",
            "passed_on": "2026-10-01",
            "expires_on": "2029-09-30",
            "state": "current",
            "certificate": "GT-4471",
            "recorded_by": w.actors["cara"],
            "recorded_at": at(7, 0),
            "withdrawn": null,
        })
    );
    let alice = person(&view, &json!(w.actors["alice"]));
    assert_eq!(training(alice, &hot)["state"], "expiring");
    assert_eq!(training(alice, &old)["state"], "expired");

    // Trained, alice requests; the override authority is told the holder's
    // training blocks an override once it is withdrawn.
    let ok = request(&w, &server, "HOT").await;
    assert_eq!(
        ok["event"]["outcome"],
        json!({"result": "state", "state": "requested"}),
        "{ok}"
    );
    let permit = get(&w, &server, "oscar", &format!("{SITE}/permits/HOT")).await;
    assert_eq!(permit["override_blocked"], Value::Null, "{permit}");
    let withdrawn = withdraw(
        &w,
        &server,
        "cara",
        &hot,
        "Certificate revoked by the provider",
    )
    .await;
    assert_eq!(withdrawn["event"]["kind"], "training_withdrawn");
    assert_eq!(
        withdrawn["event"]["outcome"],
        json!({"result": "ok"}),
        "{withdrawn}"
    );
    loop {
        let frame = feed.next().await;
        if frame.event.as_deref() == Some("training_withdrawn") {
            assert_eq!(frame.data["record"], json!(hot));
            break;
        }
    }
    let permit = get(&w, &server, "oscar", &format!("{SITE}/permits/HOT")).await;
    assert_eq!(permit["can_override"], false, "{permit}");
    assert_eq!(
        permit["override_blocked"],
        "The holder's training is not current: Hot work"
    );
    // Someone without the override role is told nothing.
    let permit = get(&w, &server, "bob", &format!("{SITE}/permits/HOT")).await;
    assert_eq!(permit["override_blocked"], Value::Null);

    let view = get(&w, &server, "alice", &format!("{SITE}/people")).await;
    let record = training(person(&view, &json!(w.actors["alice"])), &hot);
    assert_eq!(record["state"], "withdrawn");
    assert_eq!(record["certificate"], "HW-1");
    assert_eq!(
        record["withdrawn"],
        json!({
            "by": w.actors["cara"],
            "at": at(7, 0),
            "reason": "Certificate revoked by the provider",
        })
    );
    // Ruling C10: the texts are shown to the record's subject, competency
    // assessors and site admins only; other members see null.
    for (who, sees) in [
        ("alice", true),
        ("cara", true),
        ("root", true),
        ("gus", false),
        ("bob", false),
    ] {
        let view = get(&w, &server, who, &format!("{SITE}/people")).await;
        let record = training(person(&view, &json!(w.actors["alice"])), &hot);
        let (certificate, reason) = if sees {
            (json!("HW-1"), json!("Certificate revoked by the provider"))
        } else {
            (Value::Null, Value::Null)
        };
        assert_eq!(record["certificate"], certificate, "{who}: {record}");
        assert_eq!(record["withdrawn"]["reason"], reason, "{who}: {record}");
        // The rest of the record is the same for everyone.
        assert_eq!(record["state"], "withdrawn", "{who}");
        assert_eq!(record["withdrawn"]["by"], json!(w.actors["cara"]), "{who}");
    }
    // gus sees his own certificate, not alice's.
    let view = get(&w, &server, "gus", &format!("{SITE}/people")).await;
    assert_eq!(
        training(person(&view, &json!(w.actors["gus"])), "TR-1")["certificate"],
        "GT-4471"
    );

    // Withdrawing twice, an unknown record, a non-assessor: refused.
    let again = withdraw(&w, &server, "cara", &hot, "again").await;
    assert_eq!(
        again["event"]["outcome"]["error"], "AlreadyWithdrawn",
        "{again}"
    );
    let unknown = withdraw(&w, &server, "cara", "TR-99", "typo").await;
    assert_eq!(
        unknown["event"]["outcome"]["error"],
        "UnknownTrainingRecord"
    );
    let forbidden = withdraw(&w, &server, "bob", "TR-1", "not mine to say").await;
    assert_eq!(forbidden["event"]["outcome"]["error"], "Forbidden");
    let forbidden = signed(
        &w,
        &server,
        "bob",
        &format!("{SITE}/training"),
        json!({
            "actor": w.actors["gus"], "course": "gas-testing",
            "passed_on": "2026-10-01", "certificate": "X",
        }),
    )
    .await;
    assert_eq!(forbidden["event"]["outcome"]["error"], "Forbidden");
    // A bad date, an unknown course.
    let bad = signed(
        &w,
        &server,
        "cara",
        &format!("{SITE}/training"),
        json!({
            "actor": w.actors["gus"], "course": "gas-testing",
            "passed_on": "2026-12-01", "certificate": "X",
        }),
    )
    .await;
    assert_eq!(bad["event"]["outcome"]["error"], "BadTrainingDates");
    let bad = signed(
        &w,
        &server,
        "cara",
        &format!("{SITE}/training"),
        json!({
            "actor": w.actors["gus"], "course": "juggling",
            "passed_on": "2026-10-01", "certificate": "X",
        }),
    )
    .await;
    assert_eq!(bad["event"]["outcome"]["error"], "UnknownCourse");
    // Refused commands keep no text: three records, three rows.
    assert_eq!(text_rows(&opts).await, 3);

    // Malformed input is 422 and consumes nothing.
    for body in [
        json!({"actor": w.actors["gus"], "course": "gas-testing", "passed_on": "2026-10-01", "certificate": "  "}),
        json!({"actor": w.actors["gus"], "course": "gas-testing", "passed_on": "2026-10-01", "certificate": "x".repeat(201)}),
        json!({"actor": w.actors["gus"], "course": "gas-testing", "passed_on": "1 Oct", "certificate": "X"}),
        json!({"actor": w.actors["gus"], "course": "gas-testing", "passed_on": "2026-10-01", "certificate": "X", "recorded_by": "me"}),
    ] {
        let (status, resp) = w
            .client
            .post_signed(&server, "cara", &format!("{SITE}/training"), &body)
            .await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}: {resp}");
        assert_eq!(resp["error"], "invalid_input");
    }
    let (status, resp) = w
        .client
        .post_signed(
            &server,
            "cara",
            &format!("{SITE}/training/TR-1/withdraw"),
            &json!({"reason": ""}),
        )
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{resp}");
    server.stop().await;
}

/// The certificate and reason texts never reach the log: the events carry
/// `sha256(salt ‖ text)` with a per-text random salt kept beside the text
/// in the erasable store, never the plain hash of the text.
#[sqlx::test(migrations = "../permo-store/migrations")]
async fn certificate_text_not_in_the_log(_pool: PgPoolOptions, opts: PgConnectOptions) {
    let w = World::new(&opts, NAMES).await;
    let server = w.start().await;
    w.demo_site(&server, &grants()).await;
    let certificate = "CSCS-0042-ALICE-SMITH";
    let reason = "Alice Smith failed the refresher";
    let tr = record(
        &w,
        &server,
        "alice",
        "hot-work",
        "2026-10-01",
        Value::Null,
        certificate,
    )
    .await;
    let resp = withdraw(&w, &server, "cara", &tr, reason).await;
    assert_eq!(resp["event"]["outcome"], json!({"result": "ok"}), "{resp}");
    // The same certificate for someone else gets another salt.
    let other = record(
        &w,
        &server,
        "gus",
        "gas-testing",
        "2026-10-01",
        Value::Null,
        certificate,
    )
    .await;

    let log = raw_log(&opts).await;
    assert!(!log.contains(certificate), "certificate text in the log");
    assert!(!log.contains(reason), "reason text in the log");
    assert!(!log.contains(&permo_events::text_hash(certificate)));
    assert!(!log.contains(&permo_events::text_hash(reason)));

    let texts = w.store.training_texts(&SiteId::new("demo")).await.unwrap();
    let row = &texts[&tr];
    assert_eq!(row.actor, w.actors["alice"]);
    assert_eq!(row.certificate.as_deref(), Some(certificate));
    assert_eq!(row.withdrawal_reason.as_deref(), Some(reason));
    let salt = row.certificate_salt.as_deref().unwrap();
    let reason_salt = row.reason_salt.as_deref().unwrap();
    assert_eq!(salt.len(), 32);
    assert_ne!(salt, reason_salt);
    assert_ne!(Some(salt), texts[&other].certificate_salt.as_deref());

    let (_, events) = w
        .client
        .get(&server, "root", &format!("{SITE}/events?from=1&limit=500"))
        .await;
    let events = events.as_array().unwrap();
    let recorded = events
        .iter()
        .find(|e| e["event"]["kind"] == "training_recorded" && e["event"]["record"] == json!(tr))
        .unwrap();
    assert_eq!(
        recorded["event"]["certificate_sha256"],
        json!(salted_hash(salt, certificate))
    );
    let withdrawn = events
        .iter()
        .find(|e| e["event"]["kind"] == "training_withdrawn")
        .unwrap();
    assert_eq!(
        withdrawn["event"]["reason_sha256"],
        json!(salted_hash(reason_salt, reason))
    );
    assert!(!events.iter().any(|e| e.to_string().contains(certificate)));
    server.stop().await;
}

/// Erasing a person blanks their certificate and reason texts and the salts
/// (so the logged hashes can no longer be checked against a guess), and
/// keeps the record, its hashes and the trail.
#[sqlx::test(migrations = "../permo-store/migrations")]
async fn erasure_blanks_certificate_keeps_record(_pool: PgPoolOptions, opts: PgConnectOptions) {
    let w = World::new(&opts, NAMES).await;
    let server = w.start().await;
    w.demo_site(&server, &grants()).await;
    let tr = record(
        &w,
        &server,
        "alice",
        "hot-work",
        "2026-10-01",
        Value::Null,
        "HW-77",
    )
    .await;
    withdraw(&w, &server, "cara", &tr, "Alice asked").await;
    let kept = record(
        &w,
        &server,
        "gus",
        "gas-testing",
        "2026-10-01",
        Value::Null,
        "GT-1",
    )
    .await;
    let before = raw_log(&opts).await;

    w.store
        .erase_actor(&w.actors["alice"], at(7, 30))
        .await
        .unwrap();

    assert_eq!(text_row(&opts, &tr).await, Some([None, None, None, None]));
    // Nobody else's texts are touched.
    assert_eq!(
        text_row(&opts, &kept).await.unwrap()[0].as_deref(),
        Some("GT-1")
    );
    assert_eq!(raw_log(&opts).await, before, "the log is unchanged");
    let view = get(&w, &server, "root", &format!("{SITE}/people")).await;
    let alice = person(&view, &json!(w.actors["alice"]));
    assert_eq!(alice["name"], Value::Null);
    let record = training(alice, &tr);
    assert_eq!(record["course"], "hot-work");
    assert_eq!(record["state"], "withdrawn");
    assert_eq!(record["certificate"], Value::Null);
    assert_eq!(record["recorded_by"], json!(w.actors["cara"]));
    assert_eq!(record["withdrawn"]["by"], json!(w.actors["cara"]));
    assert_eq!(record["withdrawn"]["reason"], Value::Null);
    server.stop().await;
}

/// Withdrawing a record whose subject is already erased keeps no reason
/// text and no salt: only the event's hash, which can no longer be checked
/// against a guess.
#[sqlx::test(migrations = "../permo-store/migrations")]
async fn withdrawal_for_an_erased_person_keeps_no_text(
    _pool: PgPoolOptions,
    opts: PgConnectOptions,
) {
    let w = World::new(&opts, NAMES).await;
    let server = w.start().await;
    w.demo_site(&server, &grants()).await;
    let tr = record(
        &w,
        &server,
        "alice",
        "hot-work",
        "2026-10-01",
        Value::Null,
        "HW-78",
    )
    .await;
    w.store
        .erase_actor(&w.actors["alice"], at(7, 30))
        .await
        .unwrap();
    let reason = "Alice Smith left the company";
    let resp = withdraw(&w, &server, "cara", &tr, reason).await;
    assert_eq!(resp["event"]["outcome"], json!({"result": "ok"}), "{resp}");
    assert_eq!(resp["event"]["reason_sha256"].as_str().unwrap().len(), 64);
    assert_eq!(text_row(&opts, &tr).await, Some([None, None, None, None]));
    assert!(!raw_log(&opts).await.contains(reason));
    server.stop().await;
}

/// Nobody records or withdraws their own training, the assessor and the
/// site admin included. As every runtime refusal, it is recorded (`201`)
/// with the error outcome `SelfRecording`, and no text is kept.
#[sqlx::test(migrations = "../permo-store/migrations")]
async fn self_recording_is_refused(_pool: PgPoolOptions, opts: PgConnectOptions) {
    let w = World::new(&opts, NAMES).await;
    let server = w.start().await;
    w.demo_site(&server, &grants()).await;
    for who in ["cara", "root"] {
        let resp = signed(
            &w,
            &server,
            who,
            &format!("{SITE}/training"),
            json!({
                "actor": w.actors[who], "course": "gas-testing",
                "passed_on": "2026-10-01", "certificate": "MINE",
            }),
        )
        .await;
        assert_eq!(
            resp["event"]["outcome"],
            json!({"result": "error", "error": "SelfRecording"}),
            "{resp}"
        );
        assert_eq!(resp["event"]["record"], Value::Null);
    }
    assert_eq!(text_rows(&opts).await, 0);
    // root records cara's; cara cannot withdraw it.
    let resp = signed(
        &w,
        &server,
        "root",
        &format!("{SITE}/training"),
        json!({
            "actor": w.actors["cara"], "course": "gas-testing",
            "passed_on": "2026-10-01", "certificate": "CARA-1",
        }),
    )
    .await;
    assert_eq!(resp["event"]["outcome"], json!({"result": "ok"}), "{resp}");
    let tr = resp["event"]["record"].as_str().unwrap().to_string();
    let resp = withdraw(&w, &server, "cara", &tr, "I would rather not").await;
    assert_eq!(resp["event"]["outcome"]["error"], "SelfRecording", "{resp}");
    assert_eq!(text_row(&opts, &tr).await.unwrap()[2], None);
    server.stop().await;
}

/// Before activating packs that add course requirements, a site admin sees
/// who would lose the use of a role; nothing is signed or recorded.
#[sqlx::test(migrations = "../permo-store/migrations")]
async fn activation_preview_lists_lost_roles(_pool: PgPoolOptions, opts: PgConnectOptions) {
    let w = World::new(&opts, NAMES).await;
    let server = w.start().await;
    // The site runs pack 0.4.0, which requires no course.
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
    for (who, role) in [
        ("alice", "requester"),
        ("gus", "gas-tester"),
        ("oscar", "issuer"),
        ("bob", "area-authority"),
    ] {
        let (status, body) = w
            .client
            .post(
                &server,
                "root",
                &format!("{SITE}/roles"),
                &json!({"actor": w.actors[who], "role": role}),
            )
            .await;
        assert_eq!(status, StatusCode::CREATED, "{body}");
    }
    let head = w.store.head(&SiteId::new("demo")).await.unwrap().0;
    let preview = format!("{SITE}/packs/activate/preview");

    let (status, body) = w
        .client
        .post(&server, "root", &preview, &json!({"packs": [w.pin]}))
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let mut expected = vec![
        json!({"actor": w.actors["gus"], "role": "gas-tester", "courses": ["gas-testing"]}),
        json!({"actor": w.actors["oscar"], "role": "issuer", "courses": ["permit-issuer"]}),
    ];
    expected.sort_by_key(|v| v["actor"].as_str().unwrap().to_string());
    assert_eq!(body, json!({"lose_roles": expected}));

    // The activation's own body (signing fields included) is accepted and
    // nothing is consumed or recorded.
    let (status, again) = w
        .client
        .post(
            &server,
            "root",
            &preview,
            &json!({"packs": [w.pin], "signing_ticket": "unused", "statement_hash": "0".repeat(64)}),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{again}");
    assert_eq!(again, body);
    // The packs the site runs lose nobody anything.
    let (_, same) = w
        .client
        .post(&server, "root", &preview, &json!({"packs": [old]}))
        .await;
    assert_eq!(same, json!({"lose_roles": []}));
    // Admins only; an unpublished pack is 422.
    let (status, body) = w
        .client
        .post(&server, "gus", &preview, &json!({"packs": [w.pin]}))
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
    let (status, body) = w
        .client
        .post(&server, "mallory", &preview, &json!({"packs": [w.pin]}))
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{body}");
    let mut unpublished = w.pin.clone();
    unpublished["version"] = json!("9.9.9");
    let (status, body) = w
        .client
        .post(&server, "root", &preview, &json!({"packs": [unpublished]}))
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    assert_eq!(w.store.head(&SiteId::new("demo")).await.unwrap().0, head);
    server.stop().await;
}

/// Competency design §7: where a step's button would be, the permit view
/// says why the caller may not take it when the only reason is training,
/// its own (a role held with a course missing) or the holder's; someone
/// without the role sees nothing, and the step comes back once trained.
#[sqlx::test(migrations = "../permo-store/migrations")]
async fn permit_view_says_why_a_step_is_missing(_pool: PgPoolOptions, opts: PgConnectOptions) {
    let w = World::new(&opts, &["root", "alice", "bob", "ivan", "cara"]).await;
    let server = w.start().await;
    w.demo_site(
        &server,
        &[
            ("alice", "requester"),
            ("bob", "area-authority"),
            ("ivan", "issuer"),
            ("cara", "competency-assessor"),
        ],
    )
    .await;
    let hot = record(
        &w,
        &server,
        "alice",
        "hot-work",
        "2026-10-01",
        Value::Null,
        "HW-1",
    )
    .await;
    create_hot_work(&w, &server, "HOT").await;
    let resp = request(&w, &server, "HOT").await;
    assert_eq!(resp["event"]["outcome"]["state"], "requested", "{resp}");
    let resp = signed(
        &w,
        &server,
        "bob",
        &format!("{SITE}/permits/HOT/transitions"),
        json!({"transition": {"name": "approve"}}),
    )
    .await;
    assert_eq!(resp["event"]["outcome"]["state"], "approved", "{resp}");
    let view = |who: &'static str| {
        let (w, server) = (&w, &server);
        async move { get(w, server, who, &format!("{SITE}/permits/HOT")).await }
    };

    // ivan holds issuer without its course: no Issue, and the reason.
    let ivan = view("ivan").await;
    assert_eq!(ivan["allowed_transitions"], json!([]), "{ivan}");
    assert_eq!(
        ivan["blocked"],
        json!([{
            "transition": "issue",
            "reason": "Your training for the Issuer role is not current: Permit issuer authorisation",
        }])
    );
    // bob has no issuer role: nothing to explain.
    assert_eq!(view("bob").await["blocked"], json!([]));

    // ivan trained, alice's hot work withdrawn: the holder is the reason.
    record(
        &w,
        &server,
        "ivan",
        "permit-issuer",
        "2026-10-01",
        Value::Null,
        "PI-1",
    )
    .await;
    withdraw(&w, &server, "cara", &hot, "Lapsed card").await;
    let ivan = view("ivan").await;
    assert_eq!(ivan["allowed_transitions"], json!([]), "{ivan}");
    assert_eq!(
        ivan["blocked"],
        json!([{"transition": "issue", "reason": "The holder's training is not current: Hot work"}])
    );

    // alice renewed: Issue is offered and nothing is blocked.
    record(
        &w,
        &server,
        "alice",
        "hot-work",
        "2026-11-01",
        Value::Null,
        "HW-2",
    )
    .await;
    let ivan = view("ivan").await;
    assert_eq!(ivan["allowed_transitions"], json!(["issue"]), "{ivan}");
    assert_eq!(ivan["blocked"], json!([]));
    server.stop().await;
}
