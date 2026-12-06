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
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use chrono::{TimeZone, Utc};
use permo_core::{ActorId, ManualClock, PermitId, RoleId, SiteId, TimeWindow, Timestamp};
use permo_events::{Command, EventBody, decode, truncate_micros};
use permo_mod_permits::Transition;
use permo_mod_zones::SiteModel;
use permo_pack::read_pack_sources;
use permo_server::{
    ActorConfig, ActorError, ActorExit, HandleError, HookAction, LiveEvent, SiteHandle,
    spawn_site_actor,
};
use permo_service::SiteService;
use permo_spatial::Shape;
use permo_store::Store;
use sqlx::PgPool;
use tokio::sync::{Notify, broadcast};
use tokio::task::JoinHandle;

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

fn site() -> SiteId {
    SiteId::new("demo")
}

const ACTORS: [&str; 5] = ["root", "alice", "bob", "ivan", support::ASSESSOR];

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

fn model_text() -> String {
    std::fs::read_to_string(BUILDING).unwrap()
}

async fn created(store: &Store, clock: Arc<ManualClock>) -> SiteService {
    let pin = store
        .publish_pack(&read_pack_sources(Path::new(FACILITY)).unwrap(), at(6, 0))
        .await
        .unwrap();
    SiteService::create(
        store.clone(),
        clock,
        site(),
        model_text(),
        std::fs::read_to_string(VOCAB).unwrap(),
        vec![pin],
        vec![ActorId::new("root")],
    )
    .await
    .unwrap()
}

fn cfg() -> ActorConfig {
    ActorConfig {
        channel_capacity: 256,
        broadcast_capacity: 1024,
        tick_interval: Duration::from_secs(30),
        hook: None,
        event_time: permo_server::EventTime::Injected,
        write_bound: Duration::from_secs(3600),
        fence: None,
    }
}

fn spawn(
    svc: SiteService,
    clock: Arc<ManualClock>,
    cfg: ActorConfig,
) -> (SiteHandle, JoinHandle<ActorExit>) {
    let (live, _) = broadcast::channel::<LiveEvent>(cfg.broadcast_capacity);
    spawn_site_actor(svc, clock, cfg, live)
}

fn grant(actor: &str, role: &str) -> Command {
    Command::GrantRole {
        actor: ActorId::new(actor),
        role: RoleId::new(role),
    }
}

fn space(id: &str) -> Shape {
    SiteModel::from_toml_str("site_model.toml", &model_text())
        .unwrap()
        .space_shape(&permo_core::SpaceId::new(id))
        .unwrap()
        .clone()
}

fn check() -> Command {
    Command::Check {
        work_type: permo_core::WorkTypeId::new("facility-maintenance/hot-work"),
        volume: space("L2-plant-room"),
        window: TimeWindow::new(at(8, 0), Some(at(9, 0))).unwrap(),
    }
}

async fn stored_bodies(store: &Store) -> Vec<(i64, EventBody)> {
    store
        .read_events(&site())
        .await
        .unwrap()
        .into_iter()
        .map(|e| (e.seq, decode(&e.payload).unwrap()))
        .collect()
}

#[sqlx::test(migrations = "../permo-store/migrations")]
async fn commands_are_serialized_and_timestamped(pool: PgPool) {
    let store = store_of(pool).await;
    // Sub-microsecond part: the actor must truncate it.
    let start = at(7, 0) + chrono::Duration::nanoseconds(123_456_789);
    let clock = Arc::new(ManualClock::new(start));
    let svc = created(&store, clock.clone()).await;
    // Every command moves the server clock one second before it executes.
    let hook_clock = clock.clone();
    let cfg = ActorConfig {
        hook: Some(Arc::new(move |_: &Command| {
            hook_clock.advance(chrono::Duration::seconds(1));
            HookAction::Proceed
        })),
        ..cfg()
    };
    let (handle, _join) = spawn(svc, clock.clone(), cfg);

    let calls = (0..20).map(|_| handle.execute(Some(ActorId::new("root")), check()));
    let results: Vec<_> = futures::future::join_all(calls).await;
    let mut recorded: Vec<_> = results.into_iter().map(|r| r.unwrap()).collect();
    recorded.sort_by_key(|r| r.seq);
    let seqs: Vec<i64> = recorded.iter().map(|r| r.seq).collect();
    assert_eq!(seqs, (2..=21).collect::<Vec<_>>());
    for (k, r) in recorded.iter().enumerate() {
        let expected = truncate_micros(start + chrono::Duration::seconds(k as i64 + 1));
        assert_eq!(r.body.now(), Some(expected), "seq {}", r.seq);
    }
    let stored = stored_bodies(&store).await;
    assert_eq!(stored.len(), 21);
    for r in &recorded {
        assert_eq!(stored[(r.seq - 1) as usize], (r.seq, r.body.clone()));
    }
}

#[sqlx::test(migrations = "../permo-store/migrations")]
async fn snapshot_reflects_last_command(pool: PgPool) {
    let store = store_of(pool).await;
    let clock = Arc::new(ManualClock::new(at(7, 0)));
    let svc = created(&store, clock.clone()).await;
    let (handle, _join) = spawn(svc, clock, cfg());
    assert_eq!(handle.snapshot().await.unwrap().seq, 1);
    let r = handle
        .execute(Some(ActorId::new("root")), grant("alice", "requester"))
        .await
        .unwrap();
    assert_eq!(r.seq, 2);
    let snap = handle.snapshot().await.unwrap();
    assert_eq!(snap.seq, 2);
    assert_eq!(snap.state.seq, 2);
    assert!(snap.state.roles.has(&ActorId::new("alice"), "requester"));
}

#[sqlx::test(migrations = "../permo-store/migrations")]
async fn successful_commands_are_broadcast(pool: PgPool) {
    let store = store_of(pool).await;
    let clock = Arc::new(ManualClock::new(at(7, 0)));
    let svc = created(&store, clock.clone()).await;
    let (handle, _join) = spawn(svc, clock, cfg());
    let mut live = handle.subscribe();
    let r = handle
        .execute(Some(ActorId::new("root")), grant("alice", "requester"))
        .await
        .unwrap();
    let event = live.recv().await.unwrap();
    assert_eq!(event.site, site());
    assert_eq!(event.seq, r.seq);
    assert_eq!(event.body, r.body);
    // A rejected command is not broadcast.
    let rejected = handle
        .execute(Some(ActorId::new("mallory")), grant("alice", "issuer"))
        .await;
    assert!(
        matches!(rejected, Err(HandleError::Actor(ActorError::Service(_)))),
        "{rejected:?}"
    );
    assert!(matches!(
        live.try_recv(),
        Err(broadcast::error::TryRecvError::Empty)
    ));
}

/// Executes `command`, signed (if signable) with the active packs' statement
/// re-authenticated at `now` (a test path: the server signs from tickets).
/// A grantee and a permit's holder get the training the packs require of
/// them (see `support`).
async fn run(svc: &mut SiteService, actor: &str, now: Timestamp, mut command: Command) {
    // Pack 0.3.0 requires gas-line work to name a system it needs
    // isolated: such a permit names `supply` and joins the verified
    // `c-supply` (set up by root first). See `support`.
    let mut join = None;
    if let Command::CreatePermit {
        permit,
        permit_type,
        holder,
        systems,
        ..
    } = &mut command
    {
        let training = support::holder_training(svc.state(), holder.as_str(), permit_type, now);
        execute_all(svc, now, training).await;
        let needs = support::needs_for(svc.state(), permit_type);
        if !needs.is_empty() && systems.is_empty() {
            *systems = needs;
            join = Some(permit.as_str().to_string());
            let setup = support::supply_setup(svc.state(), now);
            execute_all(svc, now, setup).await;
        }
    }
    let granted = match &command {
        Command::GrantRole { actor, role } => Some((actor.clone(), role.clone())),
        _ => None,
    };
    execute(svc, actor, now, command).await;
    if let Some((grantee, role)) = granted {
        let training = support::role_training(svc.state(), grantee.as_str(), role.as_str(), now);
        execute_all(svc, now, training).await;
    }
    if let Some(permit) = join {
        execute(svc, "alice", now, support::join_supply(&permit)).await;
    }
}

/// Executes each command with its actor.
async fn execute_all(svc: &mut SiteService, now: Timestamp, commands: Vec<(ActorId, Command)>) {
    for (actor, command) in commands {
        execute(svc, actor.as_str(), now, command).await;
    }
}

async fn execute(svc: &mut SiteService, actor: &str, now: Timestamp, command: Command) {
    let command = support::signed(svc.state(), command, now);
    svc.execute(permo_events::CommandEnvelope {
        actor: Some(ActorId::new(actor)),
        now,
        command,
    })
    .await
    .unwrap();
}

fn transition(id: &str, t: Transition) -> Command {
    Command::Transition {
        permit: PermitId::new(id),
        transition: t,
        signature: None,
    }
}

#[sqlx::test(migrations = "../permo-store/migrations")]
async fn ticks_fire_on_interval(pool: PgPool) {
    let store = store_of(pool).await;
    let clock = Arc::new(ManualClock::new(at(7, 0)));
    let svc = created(&store, clock.clone()).await;

    // Phase 1: nothing to do — a no-op tick is neither recorded nor
    // broadcast.
    tokio::time::pause();
    let (handle, join) = spawn(svc, clock.clone(), cfg());
    let mut live = handle.subscribe();
    tokio::time::advance(Duration::from_secs(30)).await;
    for _ in 0..10 {
        tokio::task::yield_now().await;
    }
    drop(handle);
    assert!(matches!(join.await.unwrap(), ActorExit::Shutdown));
    tokio::time::resume();
    assert_eq!(store.head(&site()).await.unwrap().0, 1);
    assert!(matches!(
        live.try_recv(),
        Err(broadcast::error::TryRecvError::Closed)
    ));

    // Phase 2: an active permit whose window [8, 12) ends inside the next
    // tick's window.
    let mut svc = SiteService::open(store.clone(), clock.clone(), site())
        .await
        .unwrap();
    for (actor, role) in [
        ("alice", "requester"),
        ("bob", "area-authority"),
        ("ivan", "issuer"),
    ] {
        run(&mut svc, "root", at(7, 0), grant(actor, role)).await;
    }
    clock.set(at(7, 30));
    run(
        &mut svc,
        "alice",
        at(7, 5),
        Command::CreatePermit {
            permit: PermitId::new("gas"),
            permit_type: "facility-maintenance/gas-line-work".into(),
            holder: ActorId::new("alice"),
            volume: space("L2-plant-room"),
            window: TimeWindow::new(at(8, 0), Some(at(12, 0))).unwrap(),
            systems: Vec::new(),
        },
    )
    .await;
    run(
        &mut svc,
        "alice",
        at(7, 10),
        transition("gas", Transition::Request),
    )
    .await;
    run(
        &mut svc,
        "bob",
        at(7, 20),
        transition("gas", Transition::Approve),
    )
    .await;
    run(
        &mut svc,
        "ivan",
        at(7, 30),
        transition("gas", Transition::Issue),
    )
    .await;
    let before = svc.state().seq;
    clock.set(at(12, 0));

    tokio::time::pause();
    let (handle, join) = spawn(svc, clock.clone(), cfg());
    let mut live = handle.subscribe();
    tokio::time::advance(Duration::from_secs(30)).await;
    let event = live.recv().await.unwrap();
    drop(handle);
    assert!(matches!(join.await.unwrap(), ActorExit::Shutdown));
    tokio::time::resume();

    assert_eq!(event.seq, before + 1);
    let EventBody::Ticked { now, changed, .. } = &event.body else {
        panic!("{:?}", event.body);
    };
    assert_eq!(*now, at(12, 0));
    assert_eq!(changed, &vec!["gas".to_string()]);
    let stored = stored_bodies(&store).await;
    assert_eq!(
        stored[before as usize],
        (event.seq, event.body.clone()),
        "the broadcast tick is the recorded one"
    );
}

/// An active permit whose window ended while the site was not running: the
/// actor's startup tick records and broadcasts the expiry at once, without
/// a request and before the first interval tick.
#[sqlx::test(migrations = "../permo-store/migrations")]
async fn startup_tick_applies_due_expiries(pool: PgPool) {
    let store = store_of(pool).await;
    let clock = Arc::new(ManualClock::new(at(7, 30)));
    let mut svc = created(&store, clock.clone()).await;
    for (actor, role) in [
        ("alice", "requester"),
        ("bob", "area-authority"),
        ("ivan", "issuer"),
    ] {
        run(&mut svc, "root", at(7, 0), grant(actor, role)).await;
    }
    run(
        &mut svc,
        "alice",
        at(7, 5),
        Command::CreatePermit {
            permit: PermitId::new("gas"),
            permit_type: "facility-maintenance/gas-line-work".into(),
            holder: ActorId::new("alice"),
            volume: space("L2-plant-room"),
            window: TimeWindow::new(at(8, 0), Some(at(12, 0))).unwrap(),
            systems: Vec::new(),
        },
    )
    .await;
    for (actor, now, t) in [
        ("alice", at(7, 10), Transition::Request),
        ("bob", at(7, 20), Transition::Approve),
        ("ivan", at(7, 30), Transition::Issue),
    ] {
        run(&mut svc, actor, now, transition("gas", t)).await;
    }
    let before = svc.state().seq;
    clock.set(at(12, 0));

    // No interval tick within the test: only the startup tick can record.
    let cfg = ActorConfig {
        tick_interval: Duration::from_secs(3600),
        ..cfg()
    };
    let (handle, _join) = spawn(svc, clock.clone(), cfg);
    let mut live = handle.subscribe();
    let event = tokio::time::timeout(Duration::from_secs(5), live.recv())
        .await
        .expect("no startup tick")
        .unwrap();
    assert_eq!(event.seq, before + 1);
    let EventBody::Ticked { now, changed, .. } = &event.body else {
        panic!("{:?}", event.body);
    };
    assert_eq!(*now, at(12, 0));
    assert_eq!(changed, &vec!["gas".to_string()]);
    assert_eq!(store.head(&site()).await.unwrap().0, before + 1);
}

#[sqlx::test(migrations = "../permo-store/migrations")]
async fn busy_when_channel_full(pool: PgPool) {
    let store = store_of(pool).await;
    let clock = Arc::new(ManualClock::new(at(7, 0)));
    let svc = created(&store, clock.clone()).await;
    let started = Arc::new(Notify::new());
    let release = Arc::new(Notify::new());
    let (hook_started, hook_release) = (started.clone(), release.clone());
    let calls = Arc::new(AtomicUsize::new(0));
    let cfg = ActorConfig {
        channel_capacity: 1,
        hook: Some(Arc::new(move |_: &Command| {
            if calls.fetch_add(1, Ordering::SeqCst) == 0 {
                hook_started.notify_one();
                HookAction::Wait(hook_release.clone())
            } else {
                HookAction::Proceed
            }
        })),
        ..cfg()
    };
    let (handle, _join) = spawn(svc, clock, cfg);
    // The first command occupies the actor ...
    let slow = tokio::spawn({
        let handle = handle.clone();
        async move { handle.execute(Some(ActorId::new("root")), check()).await }
    });
    started.notified().await;
    // ... the second fills the channel (capacity 1) ...
    let queued = tokio::spawn({
        let handle = handle.clone();
        async move { handle.execute(Some(ActorId::new("root")), check()).await }
    });
    tokio::time::timeout(Duration::from_secs(5), async {
        while handle.tx.capacity() > 0 {
            tokio::time::sleep(Duration::from_millis(2)).await;
        }
    })
    .await
    .expect("the channel never filled");
    // ... and the third is refused at once, without waiting.
    let busy = handle.execute(Some(ActorId::new("root")), check()).await;
    assert!(matches!(busy, Err(HandleError::Busy)), "{busy:?}");
    release.notify_one();
    assert_eq!(slow.await.unwrap().unwrap().seq, 2);
    assert_eq!(queued.await.unwrap().unwrap().seq, 3);
    assert_eq!(store.head(&site()).await.unwrap().0, 3);
}

#[sqlx::test(migrations = "../permo-store/migrations")]
async fn panic_in_command_fails_actor(pool: PgPool) {
    let store = store_of(pool).await;
    let clock = Arc::new(ManualClock::new(at(7, 0)));
    let svc = created(&store, clock.clone()).await;
    let cfg = ActorConfig {
        hook: Some(Arc::new(|_: &Command| HookAction::Panic)),
        ..cfg()
    };
    let (handle, join) = spawn(svc, clock, cfg);
    let r = handle
        .execute(Some(ActorId::new("root")), grant("alice", "requester"))
        .await;
    assert!(
        matches!(r, Err(HandleError::Actor(ActorError::Stopped))),
        "{r:?}"
    );
    assert!(matches!(join.await.unwrap(), ActorExit::Failed(_)));
    let r = handle.snapshot().await.err();
    assert!(matches!(r, Some(HandleError::Stopped)), "{r:?}");
    assert_eq!(store.head(&site()).await.unwrap().0, 1);
}

#[sqlx::test(migrations = "../permo-store/migrations")]
async fn cancelled_caller_still_recorded(pool: PgPool) {
    let store = store_of(pool).await;
    let clock = Arc::new(ManualClock::new(at(7, 0)));
    let svc = created(&store, clock.clone()).await;
    let cfg = ActorConfig {
        hook: Some(Arc::new(|_: &Command| {
            HookAction::Delay(Duration::from_millis(200))
        })),
        ..cfg()
    };
    let (handle, join) = spawn(svc, clock, cfg);
    let cancelled = tokio::time::timeout(
        Duration::from_millis(20),
        handle.execute(Some(ActorId::new("root")), grant("alice", "requester")),
    )
    .await;
    assert!(cancelled.is_err());
    // Requests are served in order: the snapshot sees the cancelled command.
    let snap = handle.snapshot().await.unwrap();
    assert_eq!(snap.seq, 2);
    drop(handle);
    assert!(matches!(join.await.unwrap(), ActorExit::Shutdown));
    assert_eq!(store.head(&site()).await.unwrap().0, 2);
}

/// A second service/actor on the same database through its own pool, as a
/// second server instance would have it (`handle`'s own live channel).
async fn second_instance(
    pool: &PgPool,
    clock: Arc<ManualClock>,
    cfg: ActorConfig,
) -> (SiteHandle, JoinHandle<ActorExit>) {
    let pool_b = sqlx::postgres::PgPoolOptions::new()
        .max_connections(4)
        .connect_with((*pool.connect_options()).clone())
        .await
        .unwrap();
    let svc = SiteService::open(Store::from_pool(pool_b), clock.clone(), site())
        .await
        .unwrap();
    spawn(svc, clock, cfg)
}

/// Every event currently waiting on `live`, as seqs.
fn drain(live: &mut broadcast::Receiver<LiveEvent>) -> Vec<i64> {
    let mut seqs = Vec::new();
    while let Ok(event) = live.try_recv() {
        seqs.push(event.seq);
    }
    seqs
}

#[sqlx::test(migrations = "../permo-store/migrations")]
async fn catch_up_publishes_other_instances_events_once_in_order(pool: PgPool) {
    let store = store_of(pool.clone()).await;
    let clock = Arc::new(ManualClock::new(at(7, 0)));
    let svc = created(&store, clock.clone()).await;
    let (a, _ja) = spawn(svc, clock.clone(), cfg());
    let (b, _jb) = second_instance(&pool, clock, cfg()).await;
    // B's startup tick is over (it would catch up under the lock).
    b.snapshot().await.unwrap();
    let mut live_b = b.subscribe();
    for role in ["requester", "issuer", "fire-watch"] {
        a.execute(Some(ActorId::new("root")), grant("alice", role))
            .await
            .unwrap();
    }
    // B has heard nothing until it is asked to catch up.
    assert_eq!(b.snapshot().await.unwrap().seq, 1);
    assert!(drain(&mut live_b).is_empty());
    b.request_catch_up();
    // The snapshot queues behind the catch-up.
    assert_eq!(b.snapshot().await.unwrap().seq, 4);
    assert_eq!(drain(&mut live_b), [2, 3, 4]);
    // Nothing new: nothing published, and asking again repeats nothing.
    b.request_catch_up();
    b.snapshot().await.unwrap();
    assert!(drain(&mut live_b).is_empty());
    // A's next event reaches B's stream before B's own, each once.
    a.execute(Some(ActorId::new("root")), grant("alice", "gas-tester"))
        .await
        .unwrap();
    let own = b
        .execute(
            Some(ActorId::new("root")),
            grant("alice", "override-authority"),
        )
        .await
        .unwrap();
    assert_eq!(own.seq, 6);
    assert_eq!(drain(&mut live_b), [5, 6]);
    b.request_catch_up();
    b.snapshot().await.unwrap();
    assert!(drain(&mut live_b).is_empty());
}

#[sqlx::test(migrations = "../permo-store/migrations")]
async fn refused_write_still_publishes_what_it_caught_up(pool: PgPool) {
    let store = store_of(pool.clone()).await;
    let clock = Arc::new(ManualClock::new(at(7, 0)));
    let svc = created(&store, clock.clone()).await;
    let (a, _ja) = spawn(svc, clock.clone(), cfg());
    let (b, _jb) = second_instance(&pool, clock, cfg()).await;
    b.snapshot().await.unwrap();
    let mut live_b = b.subscribe();
    a.execute(Some(ActorId::new("root")), grant("alice", "requester"))
        .await
        .unwrap();
    // A command without an actor is refused (an `Err`, nothing recorded)...
    let refused = b.execute(None, grant("alice", "issuer")).await;
    assert!(
        matches!(
            refused,
            Err(HandleError::Actor(ActorError::Service(
                permo_service::ServiceError::Rejected(_)
            )))
        ),
        "{refused:?}"
    );
    assert_eq!(store.head(&site()).await.unwrap().0, 2);
    // ...but B learned A's event on the way, so its streams get it.
    assert_eq!(drain(&mut live_b), [2]);
    assert_eq!(b.snapshot().await.unwrap().seq, 2);
}

#[sqlx::test(migrations = "../permo-store/migrations")]
async fn snapshot_at_least_catches_up_or_refuses(pool: PgPool) {
    let store = store_of(pool.clone()).await;
    let clock = Arc::new(ManualClock::new(at(7, 0)));
    let svc = created(&store, clock.clone()).await;
    let (a, _ja) = spawn(svc, clock.clone(), cfg());
    let (b, _jb) = second_instance(&pool, clock, cfg()).await;
    b.snapshot().await.unwrap();
    let mut live_b = b.subscribe();
    let written = a
        .execute(Some(ActorId::new("root")), grant("alice", "requester"))
        .await
        .unwrap()
        .seq;
    // Already there: no catch-up, no store read needed.
    assert_eq!(b.snapshot_at_least(Some(1)).await.unwrap().seq, 1);
    assert!(drain(&mut live_b).is_empty());
    // Behind: it catches up before answering, and publishes what it read.
    let snap = b.snapshot_at_least(Some(written)).await.unwrap();
    assert_eq!(snap.seq, written);
    assert!(snap.state.roles.has(&ActorId::new("alice"), "requester"));
    assert_eq!(drain(&mut live_b), [written]);
    // The log does not reach it: refused with the head.
    let beyond = b.snapshot_at_least(Some(written + 5)).await.err();
    assert!(
        matches!(
            beyond,
            Some(HandleError::Actor(ActorError::BeyondHead { head })) if head == written
        ),
        "{beyond:?}"
    );
    assert_eq!(b.snapshot_at_least(None).await.unwrap().seq, written);
}

/// With the production time source the actor ignores its clock: the event
/// carries the database's time.
#[sqlx::test(migrations = "../permo-store/migrations")]
async fn database_time_actor_ignores_its_clock(pool: PgPool) {
    let store = store_of(pool).await;
    let clock = Arc::new(ManualClock::new(at(7, 0)));
    let svc = created(&store, clock.clone()).await;
    let (handle, _join) = spawn(
        svc,
        clock,
        ActorConfig {
            event_time: permo_server::EventTime::Database,
            ..cfg()
        },
    );
    let recorded = handle
        .execute(Some(ActorId::new("root")), grant("alice", "requester"))
        .await
        .unwrap();
    let event_time = recorded.body.now().unwrap();
    // Against the database's own clock (the host and a container VM may drift).
    let skew = (store.db_now().await.unwrap() - event_time)
        .num_seconds()
        .abs();
    assert!(
        skew < 60,
        "recorded {event_time}, the clock said {}",
        at(7, 0)
    );
}

/// A catch-up that fails midway: the events before the bad one are applied
/// and published, the state stays there, and the next write fails closed
/// without recording anything.
#[sqlx::test(migrations = "../permo-store/migrations")]
async fn catch_up_failing_midway_publishes_the_good_part_and_fails_closed(pool: PgPool) {
    let store = store_of(pool.clone()).await;
    let clock = Arc::new(ManualClock::new(at(7, 0)));
    let svc = created(&store, clock.clone()).await;
    let (a, _ja) = spawn(svc, clock.clone(), cfg());
    let (b, _jb) = second_instance(&pool, clock, cfg()).await;
    b.snapshot().await.unwrap();
    let mut live_b = b.subscribe();
    for role in ["requester", "issuer", "fire-watch"] {
        a.execute(Some(ActorId::new("root")), grant("alice", role))
            .await
            .unwrap();
    }
    // Event 3 is tampered with after the fact.
    sqlx::query("ALTER TABLE events DISABLE TRIGGER ALL")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("UPDATE events SET payload = payload || ' ' WHERE site_id = 'demo' AND seq = 3")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("ALTER TABLE events ENABLE TRIGGER ALL")
        .execute(&pool)
        .await
        .unwrap();
    b.request_catch_up();
    // Queued behind the catch-up: only event 2 was applied.
    assert_eq!(b.snapshot().await.unwrap().seq, 2);
    assert_eq!(drain(&mut live_b), [2]);
    // Writing now fails (the bad event is met again) and records nothing.
    let refused = b
        .execute(Some(ActorId::new("root")), grant("alice", "gas-tester"))
        .await;
    assert!(
        matches!(
            refused,
            Err(HandleError::Actor(ActorError::Service(
                permo_service::ServiceError::Chain(_)
            )))
        ),
        "{refused:?}"
    );
    assert_eq!(store.head(&site()).await.unwrap().0, 4);
    assert_eq!(b.snapshot().await.unwrap().seq, 2);
    assert!(drain(&mut live_b).is_empty());
}

/// A flood of catch-up requests coalesces (no task per request) and still
/// catches up, also while the command channel is full.
#[sqlx::test(migrations = "../permo-store/migrations")]
async fn catch_up_requests_coalesce_and_survive_a_full_channel(pool: PgPool) {
    let store = store_of(pool.clone()).await;
    let clock = Arc::new(ManualClock::new(at(7, 0)));
    let svc = created(&store, clock.clone()).await;
    let (a, _ja) = spawn(svc, clock.clone(), cfg());
    // B's channel holds one request; its first (hooked) command waits.
    let started = Arc::new(Notify::new());
    let release = Arc::new(Notify::new());
    let (hook_started, hook_release) = (started.clone(), release.clone());
    let first = Arc::new(AtomicUsize::new(0));
    let cfg_b = ActorConfig {
        channel_capacity: 1,
        hook: Some(Arc::new(move |_: &Command| {
            if first.fetch_add(1, Ordering::SeqCst) == 0 {
                hook_started.notify_one();
                HookAction::Wait(hook_release.clone())
            } else {
                HookAction::Proceed
            }
        })),
        ..cfg()
    };
    let (b, _jb) = second_instance(&pool, clock, cfg_b).await;
    b.snapshot().await.unwrap();
    let mut live_b = b.subscribe();
    let slow = tokio::spawn({
        let b = b.clone();
        async move { b.execute(Some(ActorId::new("root")), check()).await }
    });
    started.notified().await;
    // Fill the channel, then flood: nothing can be queued any more.
    let queued = tokio::spawn({
        let b = b.clone();
        async move { b.snapshot().await }
    });
    tokio::time::timeout(Duration::from_secs(5), async {
        while b.tx.capacity() > 0 {
            tokio::time::sleep(Duration::from_millis(2)).await;
        }
    })
    .await
    .expect("the channel never filled");
    a.execute(Some(ActorId::new("root")), grant("alice", "requester"))
        .await
        .unwrap();
    for _ in 0..5000 {
        b.request_catch_up();
    }
    release.notify_one();
    slow.await.unwrap().unwrap();
    // The write seen by the slow command's own catch-up, and the pending
    // request is satisfied afterwards: each event is published once.
    let snap = queued.await.unwrap().unwrap();
    assert_eq!(snap.seq, 3);
    assert_eq!(drain(&mut live_b), [2, 3]);
    b.snapshot().await.unwrap();
    assert!(drain(&mut live_b).is_empty());
}

/// A write that never completes (a dead connection): the actor gives up
/// after `write_bound`, answers `OutcomeUnknown` and ends failed, so the
/// supervisor reopens the site from the log.
#[sqlx::test(migrations = "../permo-store/migrations")]
async fn write_exceeding_its_bound_is_outcome_unknown_and_ends_the_actor(pool: PgPool) {
    let store = store_of(pool).await;
    let clock = Arc::new(ManualClock::new(at(7, 0)));
    let pin = store
        .publish_pack(&read_pack_sources(Path::new(FACILITY)).unwrap(), at(6, 0))
        .await
        .unwrap();
    let hung = SiteId::new("hang-bound");
    let svc = SiteService::create(
        store.clone(),
        clock.clone(),
        hung.clone(),
        model_text().replacen("id = \"demo\"", "id = \"hang-bound\"", 1),
        std::fs::read_to_string(VOCAB).unwrap(),
        vec![pin],
        vec![ActorId::new("root")],
    )
    .await
    .unwrap();
    Store::hang_appends_to(&hung);
    let cfg = ActorConfig {
        write_bound: Duration::from_millis(500),
        ..cfg()
    };
    let (handle, join) = spawn(svc, clock, cfg);
    let r = handle
        .execute(Some(ActorId::new("root")), grant("alice", "requester"))
        .await;
    assert!(
        matches!(
            r,
            Err(HandleError::Actor(ActorError::Service(
                permo_service::ServiceError::OutcomeUnknown(_)
            )))
        ),
        "{r:?}"
    );
    assert!(matches!(join.await.unwrap(), ActorExit::Failed(_)));
    assert_eq!(store.head(&hung).await.unwrap().0, 1);
}

/// A fenced instance (it lost the instance lock to an old server) refuses
/// writes and ticks, and still serves reads.
#[sqlx::test(migrations = "../permo-store/migrations")]
async fn fenced_actor_refuses_writes_but_serves_reads(pool: PgPool) {
    let store = store_of(pool).await;
    let clock = Arc::new(ManualClock::new(at(7, 0)));
    let svc = created(&store, clock.clone()).await;
    let fence = Arc::new(std::sync::atomic::AtomicBool::new(true));
    let cfg = ActorConfig {
        fence: Some(fence.clone()),
        ..cfg()
    };
    let (handle, _join) = spawn(svc, clock, cfg);
    let r = handle
        .execute(Some(ActorId::new("root")), grant("alice", "requester"))
        .await;
    assert!(
        matches!(
            r,
            Err(HandleError::Actor(ActorError::Service(
                permo_service::ServiceError::Store(permo_store::StoreError::InstanceLocked)
            )))
        ),
        "{r:?}"
    );
    assert_eq!(handle.snapshot().await.unwrap().seq, 1);
    assert_eq!(store.head(&site()).await.unwrap().0, 1);
    fence.store(false, std::sync::atomic::Ordering::SeqCst);
    let r = handle
        .execute(Some(ActorId::new("root")), grant("alice", "requester"))
        .await
        .unwrap();
    assert_eq!(r.seq, 2);
}
