#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

#[path = "../../permo-events/tests/support/mod.rs"]
mod support;

use std::path::Path;
use std::sync::Arc;

use chrono::{TimeZone, Utc};
use permo_core::{
    ActorId, Clock, ManualClock, PermitId, RoleId, SiteId, SpaceId, TimeWindow, Timestamp,
};
use permo_events::{
    Command, CommandEnvelope, EventBody, OutcomeDto, PackPin, SignatureDto, SiteState, dto,
};
use permo_mod_permits::Transition;
use permo_mod_zones::SiteModel;
use permo_pack::{PackSources, read_pack_sources};
use permo_service::{Executed, ServiceError, SiteService};
use permo_spatial::{Aabb, Shape, Vec3};
use permo_store::Store;
use sqlx::PgPool;

const VOCAB: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../packs/_vocabulary/hazards.toml"
);
const FACILITY: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../packs/facility-maintenance"
);
const BUILDING: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../scenarios/sites/demo-building.toml"
);

fn at(h: u32, m: u32) -> Timestamp {
    Utc.with_ymd_and_hms(2026, 11, 23, h, m, 0).unwrap()
}

fn win(h0: u32, h1: u32) -> TimeWindow {
    TimeWindow::new(at(h0, 0), Some(at(h1, 0))).unwrap()
}

/// Server clock: late enough that no test command is in the future.
fn clock() -> Arc<dyn Clock> {
    Arc::new(ManualClock::new(at(23, 0)))
}

/// Actors every test may reference (ids equal to their test names).
const ACTORS: [&str; 7] = [
    "root",
    "alice",
    "bob",
    "ivan",
    "fran",
    "carol",
    support::ASSESSOR,
];

/// A store whose actor table holds [`ACTORS`].
async fn store_of(pool: PgPool) -> Store {
    for id in ACTORS {
        sqlx::query("INSERT INTO actors (actor_id, display_name, created_at) VALUES ($1, $1, $2)")
            .bind(id)
            .bind(at(6, 0))
            .execute(&pool)
            .await
            .unwrap();
    }
    Store::from_pool(pool)
}

fn site() -> SiteId {
    SiteId::new("demo")
}

fn facility() -> PackSources {
    read_pack_sources(Path::new(FACILITY)).unwrap()
}

fn model_text() -> String {
    std::fs::read_to_string(BUILDING).unwrap()
}

fn space(id: &str) -> Shape {
    SiteModel::from_toml_str("site_model.toml", &model_text())
        .unwrap()
        .space_shape(&SpaceId::new(id))
        .unwrap()
        .clone()
}

fn near_plant_room() -> Shape {
    Shape::Box(Aabb {
        min: Vec3 {
            x: 15.0,
            y: 0.0,
            z: 4.0,
        },
        max: Vec3 {
            x: 16.0,
            y: 10.0,
            z: 8.0,
        },
    })
}

async fn publish(store: &Store) -> PackPin {
    store.publish_pack(&facility(), at(6, 0)).await.unwrap()
}

async fn create_with(store: &Store, packs: Vec<PackPin>) -> Result<SiteService, ServiceError> {
    SiteService::create(
        store.clone(),
        clock(),
        site(),
        model_text(),
        std::fs::read_to_string(VOCAB).unwrap(),
        packs,
        vec![ActorId::new("root")],
    )
    .await
}

async fn created(store: &Store) -> SiteService {
    let pin = publish(store).await;
    create_with(store, vec![pin]).await.unwrap()
}

async fn open(store: &Store) -> SiteService {
    SiteService::open(store.clone(), clock(), site())
        .await
        .unwrap()
}

async fn svc_execute(
    svc: &mut SiteService,
    actor: Option<&str>,
    now: Timestamp,
    command: Command,
) -> Result<Executed, ServiceError> {
    let (command, join) = isolated(svc, command, now).await;
    let command = signed(svc, command, now);
    let executed = svc
        .execute(CommandEnvelope {
            actor: actor.map(ActorId::new),
            now,
            command,
        })
        .await?;
    if let Some(permit) = join {
        run(svc, Some("alice"), now, support::join_supply(&permit))
            .await
            .unwrap();
    }
    Ok(executed)
}

/// Before a `CreatePermit`, its holder gets the training its type
/// requires of a holder. One of a type the packs require isolation for
/// names `supply`; `c-supply` is set up first (by root) and the permit
/// (held by alice) is to join it after creation (the returned permit id).
/// See `support`.
async fn isolated(
    svc: &mut SiteService,
    mut command: Command,
    now: Timestamp,
) -> (Command, Option<String>) {
    let Command::CreatePermit {
        permit,
        permit_type,
        holder,
        systems,
        ..
    } = &mut command
    else {
        return (command, None);
    };
    let training = support::holder_training(svc.state(), holder.as_str(), permit_type, now);
    run_all(svc, now, training).await;
    let needs = support::needs_for(svc.state(), permit_type);
    if needs.is_empty() || !systems.is_empty() {
        return (command, None);
    }
    *systems = needs;
    let permit = permit.as_str().to_string();
    let setup = support::supply_setup(svc.state(), now);
    run_all(svc, now, setup).await;
    (command, Some(permit))
}

/// Runs each command (signed) with its actor; each must be recorded.
async fn run_all(svc: &mut SiteService, now: Timestamp, commands: Vec<(ActorId, Command)>) {
    for (actor, command) in commands {
        let command = signed(svc, command, now);
        run_unsigned(svc, Some(actor.as_str()), now, command)
            .await
            .unwrap();
    }
}

async fn run(
    svc: &mut SiteService,
    actor: Option<&str>,
    now: Timestamp,
    command: Command,
) -> Result<EventBody, ServiceError> {
    let (command, join) = isolated(svc, command, now).await;
    let command = signed(svc, command, now);
    let body = run_unsigned(svc, actor, now, command).await?;
    if let Some(permit) = join {
        let join = signed(svc, support::join_supply(&permit), now);
        run_unsigned(svc, Some("alice"), now, join).await.unwrap();
    }
    Ok(body)
}

async fn run_unsigned(
    svc: &mut SiteService,
    actor: Option<&str>,
    now: Timestamp,
    command: Command,
) -> Result<EventBody, ServiceError> {
    svc.execute(CommandEnvelope {
        actor: actor.map(ActorId::new),
        now,
        command,
    })
    .await
    .map(|e| e.body)
}

/// `command` signed (if signable) with the active packs' statement,
/// re-authenticated at `at`.
fn signed(svc: &SiteService, command: Command, at: Timestamp) -> Command {
    support::signed(svc.state(), command, at)
}

fn grant(actor: &str, role: &str) -> Command {
    Command::GrantRole {
        actor: ActorId::new(actor),
        role: RoleId::new(role),
    }
}

fn create_permit(id: &str, ty: &str, volume: Shape) -> Command {
    Command::CreatePermit {
        permit: PermitId::new(id),
        permit_type: format!("facility-maintenance/{ty}"),
        holder: ActorId::new("alice"),
        volume,
        window: win(8, 12),
        systems: Vec::new(),
    }
}

fn transition(id: &str, t: Transition) -> Command {
    Command::Transition {
        permit: PermitId::new(id),
        transition: t,
        signature: None,
    }
}

fn outcome(body: &EventBody) -> OutcomeDto {
    match body {
        EventBody::PacksActivated { outcome, .. }
        | EventBody::RoleGranted { outcome, .. }
        | EventBody::PermitCreated { outcome, .. }
        | EventBody::PermitTransitioned { outcome, .. } => outcome.clone(),
        other => panic!("unexpected {other:?}"),
    }
}

fn state(name: &str) -> OutcomeDto {
    OutcomeDto::State { state: name.into() }
}

fn permit_state(svc: &SiteService, id: &str) -> String {
    dto::state_name(
        &svc.state()
            .runtime
            .permits
            .get(&PermitId::new(id))
            .unwrap()
            .state,
    )
    .to_string()
}

async fn staff(svc: &mut SiteService) {
    for (actor, role) in [
        ("alice", "requester"),
        ("bob", "area-authority"),
        ("ivan", "issuer"),
    ] {
        let body = run(svc, Some("root"), at(7, 0), grant(actor, role))
            .await
            .unwrap();
        assert_eq!(outcome(&body), OutcomeDto::Ok);
        let training = support::role_training(svc.state(), actor, role, at(7, 0));
        run_all(svc, at(7, 0), training).await;
    }
}

/// Requests, approves and issues `id` (created earlier) → Active.
async fn issue(svc: &mut SiteService, id: &str, h: u32) {
    run(
        svc,
        Some("alice"),
        at(h, 10),
        transition(id, Transition::Request),
    )
    .await
    .unwrap();
    run(
        svc,
        Some("bob"),
        at(h, 20),
        transition(id, Transition::Approve),
    )
    .await
    .unwrap();
    let issued = run(
        svc,
        Some("ivan"),
        at(h, 30),
        transition(id, Transition::Issue),
    )
    .await
    .unwrap();
    assert_eq!(outcome(&issued), state("active"));
}

#[sqlx::test(migrations = "../permo-store/migrations")]
async fn create_then_open_round_trip(pool: PgPool) {
    let store = store_of(pool).await;
    let mut svc = created(&store).await;
    assert_eq!(svc.site(), &site());
    assert_eq!(svc.state().seq, 1);
    staff(&mut svc).await;
    run(
        &mut svc,
        Some("alice"),
        at(7, 5),
        create_permit("gas", "gas-line-work", space("L2-plant-room")),
    )
    .await
    .unwrap();
    issue(&mut svc, "gas", 7).await;
    run(
        &mut svc,
        Some("alice"),
        at(8, 5),
        create_permit("hot", "hot-work", near_plant_room()),
    )
    .await
    .unwrap();
    run(
        &mut svc,
        Some("alice"),
        at(8, 10),
        transition("hot", Transition::Request),
    )
    .await
    .unwrap();
    let blocked = run(
        &mut svc,
        Some("bob"),
        at(8, 15),
        transition("hot", Transition::Approve),
    )
    .await
    .unwrap();
    assert_eq!(
        outcome(&blocked),
        OutcomeDto::Error {
            error: "Blocked".into()
        }
    );

    let (gas, hot) = (permit_state(&svc, "gas"), permit_state(&svc, "hot"));
    let roles = svc.state().roles.clone();
    let seq = svc.state().seq;
    let last_now = svc.state().last_now;
    let packs = svc.state().packs.clone();
    assert_eq!(seq, store.head(&site()).await.unwrap().0);
    drop(svc);

    let reopened = open(&store).await;
    assert_eq!(permit_state(&reopened, "gas"), gas);
    assert_eq!(permit_state(&reopened, "hot"), hot);
    assert_eq!(gas, "active");
    assert_eq!(reopened.state().roles, roles);
    assert_eq!(reopened.state().seq, seq);
    assert_eq!(reopened.state().last_now, last_now);
    assert_eq!(reopened.state().packs, packs);
}

#[sqlx::test(migrations = "../permo-store/migrations")]
async fn invalid_site_not_written(pool: PgPool) {
    let store = store_of(pool).await;
    let unpublished = PackPin {
        id: "facility-maintenance".into(),
        version: "0.1.0".into(),
        content_hash: "0".repeat(64),
    };
    let r = create_with(&store, vec![unpublished]).await;
    assert!(r.is_err());
    assert!(store.list_sites().await.unwrap().is_empty());

    // A published pin with a site model naming another site: also unwritten.
    let pin = publish(&store).await;
    let r = SiteService::create(
        store.clone(),
        clock(),
        SiteId::new("other"),
        model_text(),
        std::fs::read_to_string(VOCAB).unwrap(),
        vec![pin],
        vec![ActorId::new("root")],
    )
    .await;
    assert!(matches!(r, Err(ServiceError::Replay(_))));
    assert!(store.list_sites().await.unwrap().is_empty());
}

#[sqlx::test(migrations = "../permo-store/migrations")]
async fn stale_service_catches_up_instead_of_conflicting(pool: PgPool) {
    let store = store_of(pool).await;
    drop(created(&store).await);
    let mut a = open(&store).await;
    let mut b = open(&store).await;

    run(&mut a, Some("root"), at(7, 0), grant("alice", "requester"))
        .await
        .unwrap();
    let r = run(
        &mut b,
        Some("root"),
        at(7, 1),
        grant("bob", "area-authority"),
    )
    .await
    .unwrap();
    assert_eq!(outcome(&r), OutcomeDto::Ok);
    assert_eq!(b.state().seq, 3);
    assert!(b.state().roles.has(&ActorId::new("alice"), "requester"));
    assert!(b.state().roles.has(&ActorId::new("bob"), "area-authority"));
    assert_eq!(store.head(&site()).await.unwrap().0, 3);
    store.verify_chain(&site()).await.unwrap();
}

#[sqlx::test(migrations = "../permo-store/migrations")]
async fn failed_append_leaves_state_unchanged(pool: PgPool) {
    let store = store_of(pool.clone()).await;
    let mut a = created(&store).await;
    staff(&mut a).await;
    run(
        &mut a,
        Some("alice"),
        at(7, 5),
        create_permit("gm", "general-maintenance", space("L2-office")),
    )
    .await
    .unwrap();
    run(
        &mut a,
        Some("alice"),
        at(7, 10),
        transition("gm", Transition::Request),
    )
    .await
    .unwrap();
    let mut b = open(&store).await;
    assert_eq!(permit_state(&b, "gm"), "requested");

    // A writes first; B catches up and then approves.
    run(&mut a, Some("root"), at(7, 15), grant("fran", "fire-watch"))
        .await
        .unwrap();
    let r = svc_execute(
        &mut b,
        Some("bob"),
        at(7, 20),
        transition("gm", Transition::Approve),
    )
    .await
    .unwrap();
    assert_eq!(r.caught_up.len(), 1);
    assert_eq!(permit_state(&b, "gm"), "approved");
    assert_eq!(b.state().seq, a.state().seq + 1);

    // A write failure other than a conflict (no reload): the in-memory state
    // still must not get ahead of the database.
    sqlx::query(
        "CREATE FUNCTION fail_insert() RETURNS trigger AS $$ \
         BEGIN RAISE EXCEPTION 'insert refused'; END $$ LANGUAGE plpgsql",
    )
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "CREATE TRIGGER fail_insert BEFORE INSERT ON events \
         FOR EACH ROW EXECUTE FUNCTION fail_insert()",
    )
    .execute(&pool)
    .await
    .unwrap();
    let seq = b.state().seq;
    let r = run(
        &mut b,
        Some("root"),
        at(7, 21),
        grant("carol", "fire-watch"),
    )
    .await;
    // Any append failure other than a conflict is ambiguous: the service
    // reloads from the log (here: nothing was written) and says so.
    assert!(matches!(r, Err(ServiceError::OutcomeUnknown(_))), "{r:?}");
    assert!(!b.state().roles.has(&ActorId::new("carol"), "fire-watch"));
    assert_eq!(b.state().seq, seq);
    assert_eq!(b.state().last_now, Some(at(7, 20)));
    assert_eq!(store.head(&site()).await.unwrap().0, seq);
}

/// The connection drops after PostgreSQL committed the event: the service
/// cannot know the outcome, so it reloads from the log (which has the
/// event) and reports `OutcomeUnknown`; its state matches the log and the
/// next command appends after it.
#[sqlx::test(migrations = "../permo-store/migrations")]
async fn ambiguous_commit_reloads_from_log(pool: PgPool) {
    let store = store_of(pool).await;
    let mut svc = created(&store).await;
    store.fail_next_append_after_commit();
    let r = run(
        &mut svc,
        Some("root"),
        at(7, 0),
        grant("alice", "requester"),
    )
    .await;
    assert!(matches!(r, Err(ServiceError::OutcomeUnknown(_))), "{r:?}");
    // The event was committed: the reloaded state has it.
    assert_eq!(store.head(&site()).await.unwrap().0, 2);
    assert_eq!(svc.state().seq, 2);
    assert!(svc.state().roles.has(&ActorId::new("alice"), "requester"));
    // The next command appends after it (no conflict, no duplicate).
    run(
        &mut svc,
        Some("root"),
        at(7, 1),
        grant("bob", "area-authority"),
    )
    .await
    .unwrap();
    assert_eq!(svc.state().seq, 3);
    assert_eq!(store.verify_chain(&site()).await.unwrap().head_seq, 3);
}

#[sqlx::test(migrations = "../permo-store/migrations")]
async fn sr_pmt_007b_activation_recorded_and_replayed(pool: PgPool) {
    let store = store_of(pool).await;
    let mut svc = created(&store).await;
    staff(&mut svc).await;
    for (id, ty) in [("hot", "hot-work"), ("gm", "general-maintenance")] {
        run(
            &mut svc,
            Some("alice"),
            at(7, 5),
            create_permit(id, ty, space("L2-office")),
        )
        .await
        .unwrap();
    }
    issue(&mut svc, "hot", 7).await;
    issue(&mut svc, "gm", 8).await;
    assert_eq!(permit_state(&svc, "gm"), "active");

    // A stricter copy of the pack, published as 0.5.1: hot work forbids
    // general maintenance.
    let mut sources = facility();
    let v1 = "version = \"0.5.0\"";
    assert!(sources["pack.toml"].contains(v1));
    let manifest = sources["pack.toml"].replace(v1, "version = \"0.5.1\"");
    sources.insert("pack.toml".into(), manifest);
    let allowed = "a = \"hot-work\"\nb = \"general-maintenance\"\nverdict = \"allowed\"";
    let forbidden = "a = \"hot-work\"\nb = \"general-maintenance\"\nverdict = \"forbidden\"";
    assert!(sources["matrix.toml"].contains(allowed));
    let matrix = sources["matrix.toml"].replace(allowed, forbidden);
    sources.insert("matrix.toml".into(), matrix);
    let stricter = store.publish_pack(&sources, at(8, 0)).await.unwrap();
    assert_eq!(stricter.version, "0.5.1");

    let activated = run(
        &mut svc,
        Some("root"),
        at(9, 0),
        Command::ActivatePacks {
            packs: vec![stricter.clone()],
            signature: None,
        },
    )
    .await
    .unwrap();
    assert_eq!(outcome(&activated), OutcomeDto::Ok);
    let EventBody::PacksActivated { rechecks, .. } = &activated else {
        panic!("{activated:?}");
    };
    assert!(
        rechecks.iter().any(|r| r.activity == "permit:gm"),
        "{rechecks:?}"
    );
    assert_eq!(permit_state(&svc, "gm"), "suspended_system");
    assert_eq!(permit_state(&svc, "hot"), "suspended_system");
    assert_eq!(svc.state().packs, vec![stricter.clone()]);
    let seq = svc.state().seq;
    drop(svc);

    let reopened = open(&store).await;
    assert_eq!(permit_state(&reopened, "gm"), "suspended_system");
    assert_eq!(permit_state(&reopened, "hot"), "suspended_system");
    assert_eq!(reopened.state().packs, vec![stricter]);
    assert_eq!(reopened.state().seq, seq);
}

#[sqlx::test(migrations = "../permo-store/migrations")]
async fn activating_unpublished_pin_rejected_without_event(pool: PgPool) {
    let store = store_of(pool).await;
    let mut svc = created(&store).await;
    let missing = PackPin {
        id: "facility-maintenance".into(),
        version: "9.9.9".into(),
        content_hash: "0".repeat(64),
    };
    let r = run(
        &mut svc,
        Some("root"),
        at(9, 0),
        Command::ActivatePacks {
            packs: vec![missing],
            signature: None,
        },
    )
    .await;
    assert!(matches!(r, Err(ServiceError::Rejected(_))));
    assert_eq!(svc.state().seq, 1);
    assert_eq!(store.head(&site()).await.unwrap().0, 1);
}

#[sqlx::test(migrations = "../permo-store/migrations")]
async fn sr_aud_006_check_with_long_float_reopens(pool: PgPool) {
    let store = store_of(pool).await;
    let mut svc = created(&store).await;
    let volume = Shape::Box(Aabb {
        min: Vec3 {
            x: 957.600_000_000_000_1,
            y: 0.0,
            z: 4.0,
        },
        max: Vec3 {
            x: 958.0,
            y: 1.0,
            z: 8.0,
        },
    });
    run(
        &mut svc,
        Some("root"),
        at(7, 0),
        Command::Check {
            work_type: permo_core::WorkTypeId::new("facility-maintenance/hot-work"),
            volume: volume.clone(),
            window: win(8, 9),
        },
    )
    .await
    .unwrap();
    let reopened = open(&store).await;
    assert_eq!(reopened.state().seq, 2);
}

#[sqlx::test(migrations = "../permo-store/migrations")]
async fn sr_aud_007_unrecordable_input_rejected_and_site_reopens(pool: PgPool) {
    let store = store_of(pool).await;
    let mut svc = created(&store).await;
    let mut deep = near_plant_room();
    for _ in 0..130 {
        deep = Shape::Union { parts: vec![deep] };
    }
    let nan = Shape::Sphere {
        center: Vec3 {
            x: f64::NAN,
            y: 0.0,
            z: 0.0,
        },
        radius: 1.0,
    };
    let y10000 = Utc.with_ymd_and_hms(10000, 1, 1, 0, 0, 0).unwrap();
    let far = TimeWindow::new(at(8, 0), Some(y10000)).unwrap();
    for (volume, window) in [
        (nan, win(8, 9)),
        (deep, win(8, 9)),
        (near_plant_room(), far),
    ] {
        let r = run(
            &mut svc,
            Some("root"),
            at(7, 0),
            Command::Check {
                work_type: permo_core::WorkTypeId::new("facility-maintenance/hot-work"),
                volume,
                window,
            },
        )
        .await;
        assert!(
            matches!(
                r,
                Err(ServiceError::Rejected(
                    permo_events::CommandRejected::InvalidInput { .. }
                ))
            ),
            "{r:?}"
        );
    }
    assert_eq!(svc.state().seq, 1);
    assert_eq!(store.head(&site()).await.unwrap().0, 1);
    assert_eq!(open(&store).await.state().seq, 1);
}

/// The facility pack republished as `version` (different content hash).
async fn publish_as(store: &Store, version: &str) -> PackPin {
    let mut sources = facility();
    let v1 = "version = \"0.5.0\"";
    assert!(sources["pack.toml"].contains(v1));
    let manifest = sources["pack.toml"].replace(v1, &format!("version = \"{version}\""));
    sources.insert("pack.toml".into(), manifest);
    store.publish_pack(&sources, at(6, 0)).await.unwrap()
}

#[sqlx::test(migrations = "../permo-store/migrations")]
async fn sr_aud_008_non_admin_activation_with_bogus_pin_rejected(pool: PgPool) {
    let store = store_of(pool).await;
    let mut svc = created(&store).await;
    let nope = PackPin {
        id: "nope".into(),
        version: "9.9.9".into(),
        content_hash: "0".repeat(64),
    };
    let r = run(
        &mut svc,
        Some("bob"),
        at(7, 0),
        Command::ActivatePacks {
            packs: vec![nope],
            signature: None,
        },
    )
    .await;
    assert!(
        matches!(
            r,
            Err(ServiceError::Rejected(
                permo_events::CommandRejected::PackUnavailable { .. }
            ))
        ),
        "{r:?}"
    );
    assert_eq!(store.head(&site()).await.unwrap().0, 1);

    // A valid published pin by a non-admin is recorded as Forbidden and the
    // site still reopens.
    let v2 = publish_as(&store, "0.5.1").await;
    let body = run(
        &mut svc,
        Some("bob"),
        at(7, 5),
        Command::ActivatePacks {
            packs: vec![v2],
            signature: None,
        },
    )
    .await
    .unwrap();
    assert_eq!(
        outcome(&body),
        OutcomeDto::Error {
            error: "Forbidden".into()
        }
    );
    assert_eq!(open(&store).await.state().seq, 2);
}

#[sqlx::test(migrations = "../permo-store/migrations")]
async fn failed_admin_activation_reopens(pool: PgPool) {
    let store = store_of(pool).await;
    let mut svc = created(&store).await;
    let v2 = publish_as(&store, "0.5.1").await;
    // The same pack twice: an invalid pack set, recorded as InvalidPack.
    let body = run(
        &mut svc,
        Some("root"),
        at(7, 0),
        Command::ActivatePacks {
            packs: vec![v2.clone(), v2],
            signature: None,
        },
    )
    .await
    .unwrap();
    assert_eq!(
        outcome(&body),
        OutcomeDto::Error {
            error: "InvalidPack".into()
        }
    );
    assert_eq!(open(&store).await.state().seq, 2);
}

#[sqlx::test(migrations = "../permo-store/migrations")]
async fn tampered_pack_files_surface_as_store_error(pool: PgPool) {
    let store = store_of(pool.clone()).await;
    let mut svc = created(&store).await;
    let v2 = publish_as(&store, "0.5.1").await;
    for sql in [
        "ALTER TABLE pack_files DISABLE TRIGGER ALL",
        "UPDATE pack_files SET content = content || ' ' \
         WHERE version = '0.5.1' AND file_name = 'matrix.toml'",
        "ALTER TABLE pack_files ENABLE TRIGGER ALL",
    ] {
        sqlx::query(sql).execute(&pool).await.unwrap();
    }
    let r = run(
        &mut svc,
        Some("root"),
        at(7, 0),
        Command::ActivatePacks {
            packs: vec![v2],
            signature: None,
        },
    )
    .await;
    assert!(
        matches!(
            r,
            Err(ServiceError::Store(
                permo_store::StoreError::PackHashMismatch { .. }
            ))
        ),
        "{r:?}"
    );
    assert_eq!(store.head(&site()).await.unwrap().0, 1);
}

fn rejected<T>(r: &Result<T, ServiceError>) -> bool {
    matches!(r, Err(ServiceError::Rejected(_)))
}

#[sqlx::test(migrations = "../permo-store/migrations")]
async fn future_time_checked_against_database_time(pool: PgPool) {
    let store = store_of(pool).await;
    let pin = publish(&store).await;
    // The injected clock is an hour ahead; it must play no part.
    let server = Arc::new(ManualClock::new(
        store.db_now().await.unwrap() + chrono::Duration::hours(1),
    ));
    let mut svc = SiteService::create(
        store.clone(),
        server.clone(),
        site(),
        model_text(),
        std::fs::read_to_string(VOCAB).unwrap(),
        vec![pin],
        vec![ActorId::new("root")],
    )
    .await
    .unwrap();
    let before = store.db_now().await.unwrap();
    let late = before + chrono::Duration::minutes(5) + chrono::Duration::seconds(5);
    let r = run(&mut svc, None, late, Command::Tick).await;
    match r {
        Err(ServiceError::Rejected(permo_events::CommandRejected::FutureTime { now, server })) => {
            assert_eq!(now, late);
            assert!(server >= before && server <= store.db_now().await.unwrap());
        }
        other => panic!("expected FutureTime, got {other:?}"),
    }
    let r = run(&mut svc, Some("root"), late, grant("alice", "requester")).await;
    assert!(rejected(&r), "{r:?}");
    assert_eq!(store.head(&site()).await.unwrap().0, 1);
    // Four minutes ahead of the database clock is accepted.
    let ok = store.db_now().await.unwrap() + chrono::Duration::minutes(4);
    run(&mut svc, None, ok, Command::Tick).await.unwrap();
    assert_eq!(store.head(&site()).await.unwrap().0, 2);
    // The same for ticks at a supplied time.
    let r = svc
        .execute_tick_at(store.db_now().await.unwrap() + chrono::Duration::minutes(6))
        .await;
    assert!(
        matches!(
            r,
            Err(ServiceError::Rejected(
                permo_events::CommandRejected::FutureTime { .. }
            ))
        ),
        "{r:?}"
    );
}

#[sqlx::test(migrations = "../permo-store/migrations")]
async fn sr_aud_009_unknown_actor_rejected(pool: PgPool) {
    let store = store_of(pool).await;
    // An unknown admin: no site is created.
    let pin = publish(&store).await;
    let r = SiteService::create(
        store.clone(),
        clock(),
        site(),
        model_text(),
        std::fs::read_to_string(VOCAB).unwrap(),
        vec![pin.clone()],
        vec![ActorId::new("mallory")],
    )
    .await;
    assert!(
        matches!(&r, Err(ServiceError::UnknownActor(a)) if a.as_str() == "mallory"),
        "{:?}",
        r.err()
    );
    assert!(store.list_sites().await.unwrap().is_empty());

    let mut svc = create_with(&store, vec![pin]).await.unwrap();
    let unknown = |r: &Result<EventBody, ServiceError>, who: &str| matches!(r, Err(ServiceError::UnknownActor(a)) if a.as_str() == who);
    // As the acting actor.
    let r = run(&mut svc, Some("mallory"), at(7, 0), Command::Tick).await;
    assert!(r.is_ok(), "ticks are not attributed: {r:?}");
    let r = run(
        &mut svc,
        Some("mallory"),
        at(7, 0),
        grant("alice", "requester"),
    )
    .await;
    assert!(unknown(&r, "mallory"), "{r:?}");
    // As grantee, holder and handover target.
    let r = run(
        &mut svc,
        Some("root"),
        at(7, 0),
        grant("mallory", "requester"),
    )
    .await;
    assert!(unknown(&r, "mallory"), "{r:?}");
    let r = run(
        &mut svc,
        Some("root"),
        at(7, 0),
        Command::RevokeRole {
            actor: ActorId::new("mallory"),
            role: RoleId::new("requester"),
        },
    )
    .await;
    assert!(unknown(&r, "mallory"), "{r:?}");
    let mut permit = create_permit("p", "general-maintenance", space("L2-office"));
    if let Command::CreatePermit { holder, .. } = &mut permit {
        *holder = ActorId::new("mallory");
    }
    let r = run(&mut svc, Some("root"), at(7, 0), permit).await;
    assert!(unknown(&r, "mallory"), "{r:?}");
    let r = run(
        &mut svc,
        Some("root"),
        at(7, 0),
        transition(
            "p",
            Transition::Handover {
                to: ActorId::new("mallory"),
            },
        ),
    )
    .await;
    assert!(unknown(&r, "mallory"), "{r:?}");
    // Only the tick was recorded.
    assert_eq!(store.head(&site()).await.unwrap().0, 2);
}

fn record_training(trainee: &str) -> Command {
    Command::RecordTraining {
        actor: ActorId::new(trainee),
        course: permo_core::CourseId::new("permit-issuer"),
        passed_on: chrono::NaiveDate::from_ymd_opt(2026, 1, 15).unwrap(),
        expires_on: None,
        certificate_sha256: permo_events::text_hash("PI-0042"),
        signature: None,
    }
}

/// Competency design §5.2: training of an unknown or erased person is
/// refused, as a grant to one is, and nothing is recorded; a registered
/// trainee's training is recorded.
#[sqlx::test(migrations = "../permo-store/migrations")]
async fn record_training_of_unknown_trainee_rejected(pool: PgPool) {
    let store = store_of(pool).await;
    let mut svc = created(&store).await;
    let unknown = |r: &Result<EventBody, ServiceError>, who: &str| matches!(r, Err(ServiceError::UnknownActor(a)) if a.as_str() == who);
    let r = run(&mut svc, Some("root"), at(7, 0), record_training("mallory")).await;
    assert!(unknown(&r, "mallory"), "{r:?}");
    store
        .erase_actor(&ActorId::new("carol"), at(6, 30))
        .await
        .unwrap();
    let r = run(&mut svc, Some("root"), at(7, 0), record_training("carol")).await;
    assert!(unknown(&r, "carol"), "{r:?}");
    assert_eq!(store.head(&site()).await.unwrap().0, 1);
    assert!(svc.state().runtime.competency.records().is_empty());
    let r = run(&mut svc, Some("root"), at(7, 1), record_training("ivan"))
        .await
        .unwrap();
    assert!(
        matches!(&r, EventBody::TrainingRecorded { record: Some(id), .. } if id == "TR-1"),
        "{r:?}"
    );
    assert_eq!(store.head(&site()).await.unwrap().0, 2);
}

#[sqlx::test(migrations = "../permo-store/migrations")]
async fn sr_aud_009_erased_actor_rejected_as_holder_and_grantee(pool: PgPool) {
    let store = store_of(pool).await;
    let mut svc = created(&store).await;
    store
        .erase_actor(&ActorId::new("alice"), at(6, 30))
        .await
        .unwrap();
    let erased = |r: &Result<EventBody, ServiceError>| matches!(r, Err(ServiceError::UnknownActor(a)) if a.as_str() == "alice");
    let r = run(
        &mut svc,
        Some("root"),
        at(7, 0),
        grant("alice", "requester"),
    )
    .await;
    assert!(erased(&r), "{r:?}");
    let r = run(
        &mut svc,
        Some("root"),
        at(7, 0),
        create_permit("p", "general-maintenance", space("L2-office")),
    )
    .await;
    assert!(erased(&r), "{r:?}");
    let r = run(&mut svc, Some("alice"), at(7, 0), Command::Tick).await;
    assert!(r.is_ok(), "{r:?}");
    assert_eq!(store.head(&site()).await.unwrap().0, 2);
}

fn revoke_admin(actor: &str) -> Command {
    Command::RevokeRole {
        actor: ActorId::new(actor),
        role: RoleId::new(permo_events::SITE_ADMIN),
    }
}

#[sqlx::test(migrations = "../permo-store/migrations")]
async fn erased_admin_can_be_revoked(pool: PgPool) {
    let store = store_of(pool).await;
    let mut svc = created(&store).await;
    run(
        &mut svc,
        Some("root"),
        at(7, 0),
        grant("carol", permo_events::SITE_ADMIN),
    )
    .await
    .unwrap();
    store
        .erase_actor(&ActorId::new("carol"), at(7, 1))
        .await
        .unwrap();
    let body = run(&mut svc, Some("root"), at(7, 5), revoke_admin("carol"))
        .await
        .unwrap();
    assert!(matches!(&body, EventBody::RoleRevoked { outcome, .. } if *outcome == OutcomeDto::Ok));
    assert!(
        !svc.state()
            .roles
            .has(&ActorId::new("carol"), permo_events::SITE_ADMIN)
    );
    // An unregistered target is still refused.
    let r = run(&mut svc, Some("root"), at(7, 6), revoke_admin("mallory")).await;
    assert!(
        matches!(&r, Err(ServiceError::UnknownActor(a)) if a.as_str() == "mallory"),
        "{r:?}"
    );
    let reopened = open(&store).await;
    assert_eq!(reopened.state().seq, 3);
}

#[sqlx::test(migrations = "../permo-store/migrations")]
async fn last_live_admin_protected(pool: PgPool) {
    let store = store_of(pool).await;
    let mut svc = created(&store).await;
    run(
        &mut svc,
        Some("root"),
        at(7, 0),
        grant("carol", permo_events::SITE_ADMIN),
    )
    .await
    .unwrap();
    store
        .erase_actor(&ActorId::new("carol"), at(7, 1))
        .await
        .unwrap();
    let r = run(&mut svc, Some("root"), at(7, 5), revoke_admin("root")).await;
    assert!(
        matches!(
            r,
            Err(ServiceError::Rejected(
                permo_events::CommandRejected::LastLiveAdmin
            ))
        ),
        "{r:?}"
    );
    assert_eq!(store.head(&site()).await.unwrap().0, 2);
    assert_eq!(svc.state().seq, 2);
    assert!(
        svc.state()
            .roles
            .has(&ActorId::new("root"), permo_events::SITE_ADMIN)
    );
}

#[sqlx::test(migrations = "../permo-store/migrations")]
async fn invalid_finite_check_recorded_red(pool: PgPool) {
    let store = store_of(pool).await;
    let mut svc = created(&store).await;
    // Finite but inverted (min > max): recordable, answered Red by the engine.
    let inverted = Shape::Box(Aabb {
        min: Vec3 {
            x: 16.0,
            y: 10.0,
            z: 8.0,
        },
        max: Vec3 {
            x: 15.0,
            y: 0.0,
            z: 4.0,
        },
    });
    let body = run(
        &mut svc,
        Some("root"),
        at(7, 0),
        Command::Check {
            work_type: permo_core::WorkTypeId::new("facility-maintenance/hot-work"),
            volume: inverted,
            window: win(9, 10),
        },
    )
    .await
    .unwrap();
    let EventBody::CheckRecorded { decision, .. } = &body else {
        panic!("{body:?}");
    };
    assert_eq!(decision.verdict, "red");
    assert!(
        decision.reasons.iter().any(|r| r.code == "invalid-input"),
        "{decision:?}"
    );
    assert_eq!(store.head(&site()).await.unwrap().0, 2);
    let reopened = open(&store).await;
    assert_eq!(reopened.state().seq, 2);
}

#[sqlx::test(migrations = "../permo-store/migrations")]
async fn noop_tick_not_recorded(pool: PgPool) {
    let store = store_of(pool).await;
    let mut svc = created(&store).await;
    let last_now = svc.state().last_now;
    assert_eq!(svc.execute_tick_at(at(7, 0)).await.unwrap().0, None);
    assert_eq!(svc.state().seq, 1);
    assert_eq!(svc.state().last_now, last_now);
    assert_eq!(store.head(&site()).await.unwrap().0, 1);
    // The clock check still applies.
    let r = svc
        .execute_tick_at(store.db_now().await.unwrap() + chrono::Duration::minutes(6))
        .await;
    assert!(
        matches!(
            r,
            Err(ServiceError::Rejected(
                permo_events::CommandRejected::FutureTime { .. }
            ))
        ),
        "{r:?}"
    );
    assert_eq!(open(&store).await.state().seq, 1);
}

#[sqlx::test(migrations = "../permo-store/migrations")]
async fn tick_with_unchanged_rechecks_not_recorded(pool: PgPool) {
    let store = store_of(pool).await;
    let mut svc = created(&store).await;
    staff(&mut svc).await;
    run(
        &mut svc,
        Some("alice"),
        at(7, 5),
        create_permit("gas", "gas-line-work", space("L2-plant-room")),
    )
    .await
    .unwrap();
    issue(&mut svc, "gas", 7).await;
    let (seq, last_now) = (svc.state().seq, svc.state().last_now);
    // The Active permit is re-checked (same decision) and nothing expires.
    assert_eq!(svc.execute_tick_at(at(9, 0)).await.unwrap().0, None);
    assert_eq!(svc.state().seq, seq);
    assert_eq!(svc.state().last_now, last_now);
    assert_eq!(store.head(&site()).await.unwrap().0, seq);
    assert_eq!(permit_state(&svc, "gas"), "active");
    // The discarded tick left nothing that replay would disagree with.
    let reopened = open(&store).await;
    assert_eq!(reopened.state().seq, seq);
    assert_eq!(
        reopened.state().runtime.permits.get(&PermitId::new("gas")),
        svc.state().runtime.permits.get(&PermitId::new("gas"))
    );
    // A later effective tick is still recorded.
    assert!(svc.execute_tick_at(at(12, 0)).await.unwrap().0.is_some());
    assert_eq!(store.head(&site()).await.unwrap().0, seq + 1);
}

#[sqlx::test(migrations = "../permo-store/migrations")]
async fn effective_tick_recorded(pool: PgPool) {
    let store = store_of(pool).await;
    let mut svc = created(&store).await;
    staff(&mut svc).await;
    run(
        &mut svc,
        Some("alice"),
        at(7, 5),
        create_permit("gas", "gas-line-work", space("L2-plant-room")),
    )
    .await
    .unwrap();
    issue(&mut svc, "gas", 7).await;
    let seq = svc.state().seq;
    // The permit window [8, 12) ends inside the tick's window.
    let body = svc
        .execute_tick_at(at(12, 0))
        .await
        .unwrap()
        .0
        .unwrap()
        .body;
    let EventBody::Ticked { now, changed, .. } = body else {
        panic!("{body:?}");
    };
    assert_eq!(now, at(12, 0));
    assert_eq!(changed, vec!["gas".to_string()]);
    assert_eq!(svc.state().seq, seq + 1);
    assert_eq!(svc.state().last_now, Some(at(12, 0)));
    assert_eq!(store.head(&site()).await.unwrap().0, seq + 1);
    assert_eq!(permit_state(&svc, "gas"), "expired");
    let reopened = open(&store).await;
    assert_eq!(reopened.state().seq, seq + 1);
    assert_eq!(permit_state(&reopened, "gas"), "expired");
}

/// The effects guard never refuses a risk-reducing command: with the guard
/// forced to object, a suspension and an expiring tick are still appended
/// and the objection reaches the caller in `Executed::guard_objection`; a
/// command that increases risk is refused and writes nothing.
#[sqlx::test(migrations = "../permo-store/migrations")]
async fn guard_objection_never_refuses_stop_work(pool: PgPool) {
    use permo_events::state::force_guard_objection;

    let store = store_of(pool).await;
    let mut svc = created(&store).await;
    staff(&mut svc).await;
    run(
        &mut svc,
        Some("alice"),
        at(7, 5),
        create_permit("gas", "gas-line-work", space("L2-plant-room")),
    )
    .await
    .unwrap();
    issue(&mut svc, "gas", 7).await;

    let seq = svc.state().seq;
    force_guard_objection(true);
    // An increasing command is refused and nothing is written.
    let refused = svc_execute(&mut svc, Some("root"), at(8, 40), grant("carol", "issuer")).await;
    assert!(
        matches!(
            refused,
            Err(ServiceError::Rejected(
                permo_events::CommandRejected::Unrecordable { .. }
            ))
        ),
        "{refused:?}"
    );
    assert_eq!(store.head(&site()).await.unwrap().0, seq);
    // A suspension is recorded, and reports the objection.
    let suspended = svc_execute(
        &mut svc,
        Some("bob"),
        at(8, 50),
        transition(
            "gas",
            Transition::Suspend {
                reason: "gas smell".into(),
            },
        ),
    )
    .await;
    force_guard_objection(false);
    let suspended = suspended.expect("a suspension is never refused");
    assert_eq!(suspended.seq, seq + 1);
    assert!(
        suspended
            .guard_objection
            .as_deref()
            .is_some_and(|r| r.contains("forced guard objection"))
    );
    assert_eq!(store.head(&site()).await.unwrap().0, seq + 1);
    assert_eq!(permit_state(&svc, "gas"), "suspended");
    // The recorded log reopens (replays) cleanly.
    let reopened = open(&store).await;
    assert_eq!(permit_state(&reopened, "gas"), "suspended");

    // Ticks too.
    force_guard_objection(true);
    let ticked = svc.execute_tick_at(at(12, 0)).await;
    force_guard_objection(false);
    let (executed, _) = ticked.expect("a tick is never refused");
    let executed = executed.expect("the expiry is recorded");
    assert!(executed.guard_objection.is_some());
    assert_eq!(permit_state(&svc, "gas"), "expired");
    assert_eq!(permit_state(&open(&store).await, "gas"), "expired");

    // And an ordinary command reports no objection.
    let plain = svc_execute(&mut svc, Some("root"), at(12, 5), grant("carol", "issuer"))
        .await
        .unwrap();
    assert_eq!(plain.guard_objection, None);
}

#[sqlx::test(migrations = "../permo-store/migrations")]
async fn signatures_persist_and_reopen(pool: PgPool) {
    let store = store_of(pool).await;
    let mut svc = created(&store).await;
    staff(&mut svc).await;
    run(
        &mut svc,
        Some("alice"),
        at(7, 5),
        create_permit("gas", "gas-line-work", space("L2-plant-room")),
    )
    .await
    .unwrap();
    let unsigned = run_unsigned(
        &mut svc,
        Some("alice"),
        at(7, 6),
        transition("gas", Transition::Request),
    )
    .await
    .unwrap();
    let EventBody::PermitTransitioned {
        outcome, signature, ..
    } = &unsigned
    else {
        panic!("{unsigned:?}");
    };
    assert_eq!(
        *outcome,
        OutcomeDto::Error {
            error: "SignatureRequired".into()
        }
    );
    assert_eq!(*signature, None);
    assert_eq!(permit_state(&svc, "gas"), "draft");

    issue(&mut svc, "gas", 7).await;
    let seq = svc.state().seq;
    // Reopening replays every event: the recorded signatures reproduce.
    let reopened = open(&store).await;
    assert_eq!(reopened.state().seq, seq);
    assert_eq!(permit_state(&reopened, "gas"), "active");
    let events = store.read_events(&site()).await.unwrap();
    let signed: Vec<SignatureDto> = events
        .iter()
        .filter_map(|e| match permo_events::decode(&e.payload).unwrap() {
            EventBody::PermitTransitioned { signature, .. } => signature,
            _ => None,
        })
        .collect();
    assert_eq!(signed.len(), 3);
    assert!(signed.iter().all(|s| s.statement_hash.len() == 64));
}

/// A second service on the same database, through its own store.
async fn second(pool: &PgPool, clock: Arc<dyn Clock>) -> SiteService {
    SiteService::open(Store::from_pool(pool.clone()), clock, site())
        .await
        .unwrap()
}

fn permit_events(events: &[permo_store::StoredEvent], kind: &str) -> usize {
    events.iter().filter(|e| e.kind == kind).count()
}

#[sqlx::test(migrations = "../permo-store/migrations")]
async fn sr_srv_013_conflicting_approvals_across_instances(pool: PgPool) {
    let store = store_of(pool.clone()).await;
    let mut a = created(&store).await;
    staff(&mut a).await;
    // Hot work and gas-line work in one room at one time are forbidden.
    let permits = [("hot", "hot-work"), ("gas", "gas-line-work")];
    for (id, ty) in permits {
        run(
            &mut a,
            Some("alice"),
            at(7, 5),
            create_permit(id, ty, space("L2-plant-room")),
        )
        .await
        .unwrap();
    }
    for (id, _) in permits {
        run(
            &mut a,
            Some("alice"),
            at(7, 10),
            transition(id, Transition::Request),
        )
        .await
        .unwrap();
    }
    // A second instance: its own pool and store.
    let pool_b = sqlx::postgres::PgPoolOptions::new()
        .max_connections(4)
        .connect_with((*pool.connect_options()).clone())
        .await
        .unwrap();
    let mut b = SiteService::open(Store::from_pool(pool_b), clock(), site())
        .await
        .unwrap();
    let (ra, rb) = tokio::join!(
        svc_execute(
            &mut a,
            Some("bob"),
            at(7, 20),
            transition("hot", Transition::Approve)
        ),
        svc_execute(
            &mut b,
            Some("bob"),
            at(7, 20),
            transition("gas", Transition::Approve)
        ),
    );
    for r in [&ra, &rb] {
        assert!(!matches!(r, Err(ServiceError::Conflict)), "{r:?}");
    }
    let (ra, rb) = (ra.unwrap(), rb.unwrap());
    // Whoever took the lock second caught up the winner's approval.
    let (winner, loser) = if ra.caught_up.is_empty() {
        (&ra, &rb)
    } else {
        (&rb, &ra)
    };
    assert_eq!(outcome(&winner.body), state("approved"), "{winner:?}");
    assert_eq!(loser.caught_up.len(), 1, "{loser:?}");
    assert_eq!(loser.caught_up[0].body, winner.body);
    assert_eq!(loser.seq, winner.seq + 1);
    // The engine refused the loser's approval (the conflict is an error
    // outcome, not an approved state).
    match outcome(&loser.body) {
        OutcomeDto::Error { error } => assert_eq!(error, "Blocked"),
        other => panic!("expected an engine refusal, got {other:?}"),
    }
    a.catch_up().await.unwrap();
    b.catch_up().await.unwrap();
    for svc in [&a, &b] {
        let approved = ["hot", "gas"]
            .into_iter()
            .filter(|id| permit_state(svc, id) == "approved")
            .count();
        assert_eq!(approved, 1);
    }
    assert_eq!(a.state().seq, b.state().seq);
    store.verify_chain(&site()).await.unwrap();
}

#[sqlx::test(migrations = "../permo-store/migrations")]
async fn service_catches_up_before_executing(pool: PgPool) {
    let store = store_of(pool.clone()).await;
    let mut a = created(&store).await;
    let mut b = second(&pool, clock()).await;
    let ea = run(&mut a, Some("root"), at(7, 0), grant("alice", "requester"))
        .await
        .unwrap();
    assert_eq!(b.state().seq, 1);
    let r = svc_execute(
        &mut b,
        Some("root"),
        at(7, 1),
        grant("bob", "area-authority"),
    )
    .await
    .unwrap();
    assert_eq!(r.seq, 3);
    assert_eq!(r.caught_up.len(), 1);
    assert_eq!((r.caught_up[0].seq, &r.caught_up[0].body), (2, &ea));
    assert!(b.state().roles.has(&ActorId::new("alice"), "requester"));
    // Nothing left to catch up on, and the next write reports nothing.
    assert!(b.catch_up().await.unwrap().is_empty());
    let r = svc_execute(&mut b, Some("root"), at(7, 2), grant("ivan", "issuer"))
        .await
        .unwrap();
    assert!(r.caught_up.is_empty());
    // A catches up through the pool-read path.
    let seen = a.catch_up().await.unwrap();
    assert_eq!(seen.iter().map(|c| c.seq).collect::<Vec<_>>(), vec![3, 4]);
}

#[sqlx::test(migrations = "../permo-store/migrations")]
async fn pre_checks_see_caught_up_state(pool: PgPool) {
    let store = store_of(pool.clone()).await;
    let mut a = created(&store).await;
    for who in ["bob", "carol"] {
        run(
            &mut a,
            Some("root"),
            at(7, 0),
            grant(who, permo_events::SITE_ADMIN),
        )
        .await
        .unwrap();
    }
    store
        .erase_actor(&ActorId::new("carol"), at(7, 1))
        .await
        .unwrap();
    // B is opened while bob is still an admin.
    let mut b = second(&pool, clock()).await;
    run(&mut a, Some("root"), at(7, 5), revoke_admin("bob"))
        .await
        .unwrap();
    // Without the catch-up the stale state would see live bob and allow it.
    let r = svc_execute(&mut b, Some("root"), at(7, 6), revoke_admin("root")).await;
    assert!(
        matches!(
            r,
            Err(ServiceError::Rejected(
                permo_events::CommandRejected::LastLiveAdmin
            ))
        ),
        "{r:?}"
    );
    assert!(
        b.state()
            .roles
            .has(&ActorId::new("root"), permo_events::SITE_ADMIN)
    );
}

#[sqlx::test(migrations = "../permo-store/migrations")]
async fn rejected_command_still_advances_state_from_catch_up(pool: PgPool) {
    let store = store_of(pool.clone()).await;
    let mut a = created(&store).await;
    let mut b = second(&pool, clock()).await;
    run(&mut a, Some("root"), at(7, 0), grant("alice", "requester"))
        .await
        .unwrap();
    let r = svc_execute(&mut b, Some("nobody"), at(7, 1), grant("bob", "issuer")).await;
    assert!(matches!(r, Err(ServiceError::UnknownActor(_))), "{r:?}");
    assert_eq!(b.state().seq, 2);
    assert!(b.state().roles.has(&ActorId::new("alice"), "requester"));
    assert_eq!(store.head(&site()).await.unwrap().0, 2);
    // The caught-up event was not lost to the caller.
    let held = b.take_caught_up();
    assert_eq!(held.iter().map(|c| c.seq).collect::<Vec<_>>(), vec![2]);
    assert!(b.take_caught_up().is_empty());
}

#[sqlx::test(migrations = "../permo-store/migrations")]
async fn sr_srv_014_event_time_from_database_clock(pool: PgPool) {
    let store = store_of(pool.clone()).await;
    let hour = chrono::Duration::hours(1);
    let now = store.db_now().await.unwrap();
    let ahead: Arc<dyn Clock> = Arc::new(ManualClock::new(now + hour));
    let behind: Arc<dyn Clock> = Arc::new(ManualClock::new(now - hour));
    let mut a = SiteService::create(
        store.clone(),
        ahead.clone(),
        site(),
        model_text(),
        std::fs::read_to_string(VOCAB).unwrap(),
        vec![publish(&store).await],
        vec![ActorId::new("root")],
    )
    .await
    .unwrap();
    let mut b = second(&pool, behind).await;
    let start = store.db_now().await.unwrap();
    for i in 0..6 {
        let svc = if i % 2 == 0 { &mut a } else { &mut b };
        let role = [
            "requester",
            "issuer",
            "fire-watch",
            "area-authority",
            "x1",
            "x2",
        ][i];
        svc.execute_now(Some(ActorId::new("root")), grant("alice", role))
            .await
            .unwrap();
    }
    let end = store.db_now().await.unwrap();
    let events = store.read_events(&site()).await.unwrap();
    assert_eq!(events.len(), 7);
    // Every recorded time is the database's, not the injected clock's, and
    // never decreases across the two services.
    for e in &events[1..] {
        assert!(e.recorded_at >= start && e.recorded_at <= end, "{e:?}");
    }
    for pair in events.windows(2) {
        assert!(pair[0].recorded_at <= pair[1].recorded_at);
    }
    // A caller-supplied command time does not set the recorded time either.
    // (one second ahead of the database clock, which the check allows)
    let supplied = store.db_now().await.unwrap() + chrono::Duration::seconds(1);
    let e = svc_execute(&mut a, Some("root"), supplied, grant("bob", "issuer"))
        .await
        .unwrap();
    let last = store.read_events(&site()).await.unwrap().pop().unwrap();
    assert_eq!(last.seq, e.seq);
    assert!(last.recorded_at >= end && last.recorded_at != supplied);
}

#[sqlx::test(migrations = "../permo-store/migrations")]
async fn double_tick_records_one_expiry(pool: PgPool) {
    let store = store_of(pool.clone()).await;
    let mut a = created(&store).await;
    staff(&mut a).await;
    run(
        &mut a,
        Some("alice"),
        at(7, 5),
        create_permit("gas", "gas-line-work", space("L2-plant-room")),
    )
    .await
    .unwrap();
    issue(&mut a, "gas", 7).await;
    let mut b = second(&pool, clock()).await;
    // The permit window ended long before the database's "now".
    let (ra, rb) = tokio::join!(a.execute_tick(), b.execute_tick());
    let (ra, rb) = (ra.unwrap(), rb.unwrap());
    let recorded = [&ra.0, &rb.0].iter().filter(|r| r.is_some()).count();
    assert_eq!(recorded, 1, "{ra:?} {rb:?}");
    let events = store.read_events(&site()).await.unwrap();
    let expiring = events
        .iter()
        .filter(|e| e.kind == "ticked" && e.payload.contains("\"gas\""))
        .count();
    assert_eq!(expiring, 1);
    assert_eq!(permit_events(&events, "ticked"), 1);
    // The loser caught the winner's tick up and saw nothing left to do.
    let loser = if ra.0.is_none() { &ra } else { &rb };
    assert_eq!(loser.1.len(), 1);
    // A later tick has nothing to do and records nothing.
    let (none, _) = a.execute_tick().await.unwrap();
    assert!(none.is_none());
    assert_eq!(permit_state(&a, "gas"), "expired");
    store.verify_chain(&site()).await.unwrap();
}

async fn tamper(pool: &PgPool, sql: &str) {
    for stmt in [
        "ALTER TABLE events DISABLE TRIGGER ALL",
        sql,
        "ALTER TABLE events ENABLE TRIGGER ALL",
    ] {
        sqlx::query(stmt).execute(pool).await.unwrap();
    }
}

#[sqlx::test(migrations = "../permo-store/migrations")]
async fn catch_up_verifies_chain_like_open(pool: PgPool) {
    use permo_store::ChainError;
    let store = store_of(pool.clone()).await;
    let mut a = created(&store).await;
    let mut b = second(&pool, clock()).await;
    run(&mut a, Some("root"), at(7, 0), grant("alice", "requester"))
        .await
        .unwrap();
    // A forged payload with its stored hash left alone.
    tamper(
        &pool,
        "UPDATE events SET payload = replace(payload, 'alice', 'bobby') WHERE seq = 2",
    )
    .await;
    let r = b.catch_up().await;
    assert!(
        matches!(
            r,
            Err(ServiceError::Chain(ChainError::HashMismatch { seq: 2 }))
        ),
        "{r:?}"
    );
    assert_eq!(b.state().seq, 1);
    // The next write fails closed too, writing nothing.
    let r = b
        .execute_now(Some(ActorId::new("root")), grant("bob", "issuer"))
        .await;
    assert!(
        matches!(
            r,
            Err(ServiceError::Chain(ChainError::HashMismatch { seq: 2 }))
        ),
        "{r:?}"
    );
    assert_eq!(b.state().seq, 1);
    assert_eq!(store.head(&site()).await.unwrap().0, 2);
    assert!(!b.state().roles.has(&ActorId::new("alice"), "requester"));
}

#[sqlx::test(migrations = "../permo-store/migrations")]
async fn catch_up_rejects_a_broken_link(pool: PgPool) {
    use permo_store::ChainError;
    let store = store_of(pool.clone()).await;
    let mut a = created(&store).await;
    let mut b = second(&pool, clock()).await;
    run(&mut a, Some("root"), at(7, 0), grant("alice", "requester"))
        .await
        .unwrap();
    tamper(
        &pool,
        "UPDATE events SET prev_hash = repeat('0', 64) WHERE seq = 2",
    )
    .await;
    let r = b
        .execute_now(Some(ActorId::new("root")), grant("bob", "issuer"))
        .await;
    assert!(
        matches!(
            r,
            Err(ServiceError::Chain(ChainError::BrokenLink { seq: 2 }))
        ),
        "{r:?}"
    );
    assert_eq!(b.state().seq, 1);
}

#[sqlx::test(migrations = "../permo-store/migrations")]
async fn sequence_conflict_reloads_and_reports_conflict(pool: PgPool) {
    let store = store_of(pool.clone()).await;
    let mut a = created(&store).await;
    let mut b = second(&pool, clock()).await;
    run(&mut a, Some("root"), at(7, 0), grant("alice", "requester"))
        .await
        .unwrap();
    // The site lock makes a stale append unreachable; the hook makes B skip
    // its catch-up so its append meets the head A moved.
    b.skip_next_catch_up();
    let r = svc_execute(&mut b, Some("root"), at(7, 1), grant("bob", "issuer")).await;
    assert!(matches!(r, Err(ServiceError::Conflict)), "{r:?}");
    let head = store.head(&site()).await.unwrap().0;
    assert_eq!(head, 2);
    assert_eq!(b.state().seq, head);
    assert!(b.state().roles.has(&ActorId::new("alice"), "requester"));
    assert!(!b.state().roles.has(&ActorId::new("bob"), "issuer"));
    // The retry succeeds.
    let r = svc_execute(&mut b, Some("root"), at(7, 1), grant("bob", "issuer"))
        .await
        .unwrap();
    assert_eq!(r.seq, 3);
    store.verify_chain(&site()).await.unwrap();
}

/// A `sites.head_hash` that is not the hash of the last verified event
/// (tampered head row): the write is refused, nothing is appended.
#[sqlx::test(migrations = "../permo-store/migrations")]
async fn write_refuses_a_head_hash_that_is_not_the_verified_one(pool: PgPool) {
    use permo_store::ChainError;
    let store = store_of(pool.clone()).await;
    let mut a = created(&store).await;
    for stmt in [
        "ALTER TABLE sites DISABLE TRIGGER ALL",
        "UPDATE sites SET head_hash = repeat('a', 64) WHERE site_id = 'demo'",
        "ALTER TABLE sites ENABLE TRIGGER ALL",
    ] {
        sqlx::query(stmt).execute(&pool).await.unwrap();
    }
    let r = a
        .execute_now(Some(ActorId::new("root")), grant("alice", "requester"))
        .await;
    assert!(
        matches!(
            r,
            Err(ServiceError::Chain(ChainError::HashMismatch { seq: 1 }))
        ),
        "{r:?}"
    );
    assert_eq!(store.head(&site()).await.unwrap().0, 1);
    assert_eq!(store.read_events(&site()).await.unwrap().len(), 1);
}

// ---- engine upgrades ----

/// A site that an older exact engine (0.2.0) recorded: its `SiteCreated`
/// only (no engine can execute commands on an old site any more).
async fn seed_old_site(store: &Store) {
    let pin = publish(store).await;
    store
        .create_site(
            &site(),
            permo_store::NewEvent {
                body: EventBody::SiteCreated {
                    site: "demo".into(),
                    engine_version: "0.2.0".into(),
                    site_model_toml: model_text(),
                    vocabulary_toml: std::fs::read_to_string(VOCAB).unwrap(),
                    packs: vec![pin],
                    admins: vec!["root".into()],
                },
                recorded_at: at(6, 0),
            },
        )
        .await
        .unwrap();
}

/// Records, as another (newer) build would, an `EngineUpgraded` to an engine
/// this build does not know.
async fn record_newer_upgrade(store: &Store, svc: &SiteService) {
    let mut write = store.begin_site_write(&site()).await.unwrap();
    let now = write.now().await.unwrap();
    let head = write.head();
    let mut checkpoint = svc.state().checkpoint();
    checkpoint.engine = "99.0.0-test".into();
    checkpoint.seq = head + 1;
    checkpoint.last_now = Some(now);
    let body = EventBody::EngineUpgraded {
        from: permo_events::ENGINE_VERSION.into(),
        to: "99.0.0-test".into(),
        now,
        rechecks: vec![],
        checkpoint,
    };
    write
        .append(
            head,
            &[permo_store::NewEvent {
                body,
                recorded_at: now,
            }],
        )
        .await
        .unwrap();
    write.commit().await.unwrap();
}

#[sqlx::test(migrations = "../permo-store/migrations")]
async fn upgrade_records_once_and_the_other_instance_catches_up(pool: PgPool) {
    let store = store_of(pool).await;
    seed_old_site(&store).await;
    let mut first = open(&store).await;
    let mut second = open(&store).await;
    assert!(first.state().needs_upgrade());
    assert_eq!(first.state().effective_engine(), "0.2.0");

    let executed = first.upgrade().await.unwrap().expect("the first upgrades");
    assert_eq!(executed.seq, 2);
    let EventBody::EngineUpgraded { from, to, .. } = &executed.body else {
        panic!("not an upgrade: {:?}", executed.body);
    };
    assert_eq!(
        (from.as_str(), to.as_str()),
        ("0.2.0", permo_events::ENGINE_VERSION)
    );
    assert!(!first.state().needs_upgrade());

    // The second one meets the first one's event while catching up: nothing
    // is written, the event is reported as caught up.
    assert!(second.upgrade().await.unwrap().is_none());
    assert!(!second.state().needs_upgrade());
    let caught = second.take_caught_up();
    assert_eq!(caught.len(), 1);
    assert_eq!(caught[0].seq, 2);
    // Upgraded sites are left alone.
    assert!(first.upgrade().await.unwrap().is_none());
    assert_eq!(store.read_events(&site()).await.unwrap().len(), 2);
    // The upgraded site serves commands again.
    first
        .execute_now(Some(ActorId::new("root")), grant("alice", "requester"))
        .await
        .unwrap();
}

#[sqlx::test(migrations = "../permo-store/migrations")]
async fn open_never_writes(pool: PgPool) {
    let store = store_of(pool).await;
    seed_old_site(&store).await;
    let mut svc = open(&store).await;
    assert!(svc.state().needs_upgrade());
    assert_eq!(store.read_events(&site()).await.unwrap().len(), 1);
    // Commands wait for the upgrade; nothing is recorded meanwhile.
    let refused = svc
        .execute_now(Some(ActorId::new("root")), grant("alice", "requester"))
        .await;
    assert!(rejected(&refused), "{refused:?}");
    assert_eq!(store.read_events(&site()).await.unwrap().len(), 1);
}

#[sqlx::test(migrations = "../permo-store/migrations")]
async fn an_upgrade_past_this_engine_is_refused_and_nothing_is_written(pool: PgPool) {
    let store = store_of(pool).await;
    let mut svc = created(&store).await;
    record_newer_upgrade(&store, &svc).await;
    let events = || async { store.read_events(&site()).await.unwrap().len() };
    assert_eq!(events().await, 2);

    let write = svc
        .execute_now(Some(ActorId::new("root")), grant("alice", "requester"))
        .await;
    assert!(
        matches!(&write, Err(ServiceError::Upgraded { to }) if to == "99.0.0-test"),
        "{write:?}"
    );
    assert!(matches!(
        svc.execute_tick().await,
        Err(ServiceError::Upgraded { .. })
    ));
    assert!(matches!(
        svc.catch_up().await,
        Err(ServiceError::Upgraded { .. })
    ));
    assert!(matches!(
        svc.upgrade().await,
        Err(ServiceError::Upgraded { .. })
    ));
    // Not applied, nothing written.
    assert_eq!(svc.state().seq, 1);
    assert_eq!(events().await, 2);
}

/// A comma or colon in a space id would corrupt the recorded
/// `atmosphere-unsafe:<tag>:<spaces>` reason code (spaces joined by
/// commas), so a new site refuses both; nothing is written. Logs recorded
/// before keep replaying (`SiteState::create` is unchanged).
#[sqlx::test(migrations = "../permo-store/migrations")]
async fn new_site_refuses_comma_and_colon_in_space_ids(pool: PgPool) {
    let store = store_of(pool).await;
    let pin = publish(&store).await;
    for bad in ["L2,office", "L2:office"] {
        let text = model_text().replace("id = \"L2-office\"", &format!("id = {bad:?}"));
        assert_ne!(text, model_text());
        let r = SiteService::create(
            store.clone(),
            clock(),
            site(),
            text.clone(),
            std::fs::read_to_string(VOCAB).unwrap(),
            vec![pin.clone()],
            vec![ActorId::new("root")],
        )
        .await;
        assert!(
            matches!(
                &r,
                Err(ServiceError::Replay(permo_events::ReplayError::Zones(
                    permo_mod_zones::ZonesError::ReservedCharacter { .. }
                )))
            ),
            "{bad}: {:?}",
            r.err()
        );
        assert!(store.list_sites().await.unwrap().is_empty());
        // Replaying a recorded site with such an id is unchanged.
        let body = EventBody::SiteCreated {
            site: site().as_str().to_string(),
            engine_version: permo_events::ENGINE_VERSION.to_string(),
            site_model_toml: text,
            vocabulary_toml: std::fs::read_to_string(VOCAB).unwrap(),
            packs: vec![pin.clone()],
            admins: vec!["root".into()],
        };
        let resolver = store
            .resolver_for(std::slice::from_ref(&body))
            .await
            .unwrap();
        assert!(SiteState::create(&body, &resolver).is_ok(), "{bad}");
    }
}
