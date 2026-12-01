//! Store-backed commands (database, packs, sites, events, actors). Every
//! function takes an open `Store` and returns the text to print.

use std::fmt::Write as _;
use std::io::BufRead;
use std::path::Path;
use std::sync::Arc;

use anyhow::{Context, Result, anyhow};
use chrono::SecondsFormat;
use permo_core::{ActorId, Clock, SiteId};
use permo_events::{
    ENGINE_VERSION, EventBody, MemoryResolver, ReplayError, ReplayPlan, SegmentMode,
    recheck as recheck_log, replay, replay_plan,
};
use permo_pack::read_pack_sources;
use permo_service::SiteService;
use permo_store::{Store, StoreError, TokenId};

/// A usage error (exit code 2).
#[derive(Debug, thiserror::Error)]
pub enum UsageError {
    #[error("no database URL: pass --database-url or set PERMO_DATABASE_URL")]
    MissingDatabaseUrl,
}

impl UsageError {
    pub fn exit_code(&self) -> u8 {
        2
    }
}

/// The database URL from `--database-url`, else from the environment value.
pub fn database_url(arg: Option<&str>, env: Option<&str>) -> Result<String, UsageError> {
    arg.or(env)
        .filter(|u| !u.is_empty())
        .map(str::to_string)
        .ok_or(UsageError::MissingDatabaseUrl)
}

pub async fn db_migrate(store: &Store) -> Result<String> {
    store.migrate().await?;
    Ok("migrated".to_string())
}

/// Publishes the pack in `dir`; prints `<id>@<version> <content_hash>`.
pub async fn pack_publish(store: &Store, clock: &dyn Clock, dir: &Path) -> Result<String> {
    let sources =
        read_pack_sources(dir).with_context(|| format!("reading pack {}", dir.display()))?;
    let pin = store.publish_pack(&sources, clock.now()).await?;
    Ok(format!("{}@{} {}", pin.id, pin.version, pin.content_hash))
}

/// Creates a site; `packs` are `<ID>@<VERSION>` specs resolved to their
/// published pins.
pub async fn site_create(
    store: &Store,
    clock: Arc<dyn Clock>,
    site: &str,
    site_file: &Path,
    vocabulary: &Path,
    packs: &[String],
    admins: &[String],
) -> Result<String> {
    let site_model = std::fs::read_to_string(site_file)
        .with_context(|| format!("reading {}", site_file.display()))?;
    let vocab = std::fs::read_to_string(vocabulary)
        .with_context(|| format!("reading {}", vocabulary.display()))?;
    let mut pins = Vec::new();
    for spec in packs {
        let (id, version) = spec
            .split_once('@')
            .ok_or_else(|| anyhow!("pack `{spec}` must be <ID>@<VERSION>"))?;
        pins.push(store.pack_pin(id, version).await?);
    }
    let admins: Vec<ActorId> = admins.iter().map(ActorId::new).collect();
    let n = pins.len();
    SiteService::create(
        store.clone(),
        clock,
        SiteId::new(site),
        site_model,
        vocab,
        pins,
        admins,
    )
    .await?;
    Ok(format!("created {site} with {n} packs"))
}

/// What `events verify` could say about the engine segments.
enum Segments {
    Checked(ReplayPlan, MemoryResolver),
    /// The log cannot be planned or resolved by this build (a log past this
    /// engine, an unknown engine, unavailable pack sources): not a verdict.
    NotChecked(String),
}

/// Plans and replays the verified log (read-only). Only genuine inability
/// is "not checked" (`ReplayError::is_inability`; a pin that was never
/// published, `StoreError::PackNotFound`); every other error, pack integrity
/// failures included, is an error.
async fn check_segments(store: &Store, bodies: &[EventBody]) -> Result<Segments> {
    let failed = |e: ReplayError| anyhow!("replay failed: {e} ({e:?})");
    let plan = match replay_plan(bodies) {
        Ok(plan) => plan,
        Err(e) if e.is_inability() => return Ok(Segments::NotChecked(format!("{e} ({e:?})"))),
        Err(e) => return Err(failed(e)),
    };
    let resolver = match store.resolver_for(bodies).await {
        Ok(r) => r,
        Err(e @ StoreError::PackNotFound { .. }) => {
            return Ok(Segments::NotChecked(format!(
                "pack sources absent: {e} ({e:?})"
            )));
        }
        Err(e) => return Err(anyhow!("pack sources failed: {e} ({e:?})")),
    };
    match replay(bodies, &resolver) {
        Ok(_) => Ok(Segments::Checked(plan, resolver)),
        Err(e) if e.is_inability() => Ok(Segments::NotChecked(format!("{e} ({e:?})"))),
        Err(e) => Err(failed(e)),
    }
}

/// Verifies the hash chain and replays the log as an open would (read-only),
/// then prints one line per engine segment: how it was checked
/// (`re-executed`, `applied as recorded`, or `chain only` before the
/// starting checkpoint). With `recheck`, every segment of an older engine is
/// also re-executed under the running engine and each event it would decide
/// differently is listed (informational). The chain verdict is always
/// printed first; a build that is unable to check the segments (unknown
/// engine, pack sources absent, a breaking replay without effects) prints
/// `segments: not checked (reason)` and still succeeds. Anything else (a
/// broken chain, a pack that fails its integrity checks, a divergence, ...)
/// fails, with the error's variant name.
pub async fn events_verify(store: &Store, site: &str, recheck: bool) -> Result<String> {
    let (report, bodies) = store
        .verify_chain_bodies(&SiteId::new(site))
        .await
        .map_err(|e| anyhow!("chain verification failed: {e} ({e:?})"))?;
    let mut out = format!(
        "ok: {} events, head {} {}",
        report.events, report.head_seq, report.head_hash
    );
    let (plan, resolver) = match check_segments(store, &bodies).await {
        Ok(Segments::Checked(plan, resolver)) => (plan, resolver),
        Ok(Segments::NotChecked(reason)) => {
            writeln!(out)?;
            write!(out, "segments: not checked ({reason})")?;
            if recheck {
                writeln!(out)?;
                write!(out, "recheck: not run (segments not checked)")?;
            }
            return Ok(out);
        }
        // The chain is sound; say so beside the segment failure.
        Err(e) => return Err(anyhow!("{e} (the hash chain itself verified: {out})")),
    };
    if plan.start_seq > 1 {
        writeln!(out)?;
        write!(out, "prefix to seq {}: chain only", plan.start_seq - 1)?;
    }
    for segment in &plan.segments {
        let mode = match segment.mode {
            SegmentMode::Reexecuted => "re-executed",
            SegmentMode::Recorded => "applied as recorded",
            SegmentMode::ChainOnly => "chain only",
        };
        writeln!(out)?;
        write!(
            out,
            "segment engine {} seq {}..{}: {mode}",
            segment.engine, segment.first_seq, segment.last_seq
        )?;
    }
    if recheck {
        let rechecked =
            recheck_log(&bodies, &resolver).map_err(|e| anyhow!("recheck failed: {e} ({e:?})"))?;
        for note in &rechecked.notes {
            writeln!(out)?;
            write!(out, "recheck note: {note}")?;
        }
        writeln!(out)?;
        if rechecked.changed.is_empty() {
            write!(
                out,
                "recheck under engine {ENGINE_VERSION}: no older event decides differently"
            )?;
        } else {
            write!(
                out,
                "recheck under engine {ENGINE_VERSION}: {} older event(s) would decide differently",
                rechecked.changed.len()
            )?;
            for e in &rechecked.changed {
                writeln!(out)?;
                write!(out, "  seq {} {}", e.seq, e.kind)?;
                for d in &e.diffs {
                    writeln!(out)?;
                    write!(out, "    {d}")?;
                }
            }
        }
    }
    Ok(out)
}

/// Verifies then replays the site; failure carries the error with its
/// variant name.
pub async fn events_replay(store: &Store, clock: Arc<dyn Clock>, site: &str) -> Result<String> {
    let svc = SiteService::open(store.clone(), clock, SiteId::new(site))
        .await
        .map_err(|e| anyhow!("replay failed: {e} ({e:?})"))?;
    let state = svc.state();
    let permits = state.runtime.permits.permits().count();
    Ok(format!(
        "ok: {} events replayed, {permits} permits",
        state.seq
    ))
}

/// One line per event from `from` (default 1): `seq kind recorded_at hash[..12]`.
pub async fn events_show(store: &Store, site: &str, from: Option<i64>) -> Result<String> {
    let site_id = SiteId::new(site);
    let events = store.read_events(&site_id).await?;
    let from = from.unwrap_or(1);
    let mut out = String::new();
    for e in events.iter().filter(|e| e.seq >= from) {
        let short = e.hash.get(..12).unwrap_or(&e.hash);
        writeln!(
            out,
            "{} {} {} {}",
            e.seq,
            e.kind,
            e.recorded_at.to_rfc3339_opts(SecondsFormat::Micros, true),
            short
        )?;
    }
    Ok(out.trim_end().to_string())
}

pub async fn actor_create(
    store: &Store,
    clock: &dyn Clock,
    name: Option<&str>,
    contact: Option<&str>,
) -> Result<String> {
    let id = store.create_actor(name, contact, clock.now()).await?;
    Ok(id.as_str().to_string())
}

pub async fn actor_erase(store: &Store, clock: &dyn Clock, id: &str) -> Result<String> {
    store.erase_actor(&ActorId::new(id), clock.now()).await?;
    Ok(format!("erased {id}"))
}

/// Reads one line (the password) from `input`, without its line ending.
fn read_password(input: &mut dyn BufRead) -> Result<String> {
    let mut line = String::new();
    input.read_line(&mut line).context("reading password")?;
    Ok(line.trim_end_matches(['\r', '\n']).to_string())
}

/// Creates a login for `actor`; the password comes from `password_in` (stdin
/// in the binary), never from arguments. Prints the account id.
pub async fn account_create(
    store: &Store,
    clock: &dyn Clock,
    actor: &str,
    username: &str,
    password_in: &mut dyn BufRead,
) -> Result<String> {
    let password = read_password(password_in)?;
    let id = store
        .create_account(&ActorId::new(actor), username, &password, clock.now())
        .await?;
    Ok(id.as_str().to_string())
}

/// Verifies the password read from `password_in` and issues a token; prints
/// `<token_id> <token>` — the token is shown only here.
pub async fn token_issue(
    store: &Store,
    clock: &dyn Clock,
    username: &str,
    label: &str,
    password_in: &mut dyn BufRead,
) -> Result<String> {
    let password = read_password(password_in)?;
    let principal = store
        .verify_password(username, &password)
        .await?
        .ok_or_else(|| anyhow!("invalid username or password"))?;
    let (id, token) = store
        .issue_token(&principal.account, label, clock.now())
        .await?;
    Ok(format!("{} {token}", id.as_str()))
}

pub async fn token_revoke(store: &Store, clock: &dyn Clock, token_id: &str) -> Result<String> {
    store
        .revoke_token(&TokenId::new(token_id), clock.now())
        .await?;
    Ok(format!("revoked {token_id}"))
}
