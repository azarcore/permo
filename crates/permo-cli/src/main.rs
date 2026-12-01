//! `permo` command line: pack validation, scenario runner, store tools and
//! the server.

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;

use anyhow::{Context, Result};
use clap::{Parser, Subcommand};
use permo_cli::scenario::{ScenarioError, ScenarioReport, run_scenario, run_scenario_recorded};
use permo_cli::store_cmd::{self, UsageError};
use permo_core::{Clock, SystemClock};
use permo_pack::{PackSet, load_pack, load_vocabulary};
use permo_store::Store;

#[derive(Parser)]
#[command(name = "permo", about = "Permo permit-to-work engine tools")]
struct Cli {
    /// PostgreSQL URL for the store commands (default: env PERMO_DATABASE_URL).
    #[arg(long, global = true)]
    database_url: Option<String>,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Rule pack tools.
    Pack {
        #[command(subcommand)]
        command: PackCommand,
    },
    /// Scenario tools.
    Scenario {
        #[command(subcommand)]
        command: ScenarioCommand,
    },
    /// Database tools.
    Db {
        #[command(subcommand)]
        command: DbCommand,
    },
    /// Site tools.
    Site {
        #[command(subcommand)]
        command: SiteCommand,
    },
    /// Event log tools.
    Events {
        #[command(subcommand)]
        command: EventsCommand,
    },
    /// Actor tools.
    Actor {
        #[command(subcommand)]
        command: ActorCommand,
    },
    /// Login accounts (password is read from stdin).
    Account {
        #[command(subcommand)]
        command: AccountCommand,
    },
    /// API tokens.
    Token {
        #[command(subcommand)]
        command: TokenCommand,
    },
    /// Prints the server's OpenAPI document (JSON) to stdout; needs no
    /// database or running server.
    Openapi,
    /// Runs the HTTP server until SIGINT/SIGTERM. Every config value can be
    /// overridden by env `PERMO_<FIELD_UPPER>`; `--database-url` overrides
    /// both.
    Serve {
        /// TOML configuration file.
        #[arg(long)]
        config: PathBuf,
    },
}

#[derive(Subcommand)]
enum AccountCommand {
    /// Creates a login for an actor; reads the password from stdin.
    Create {
        #[arg(long)]
        actor: String,
        #[arg(long)]
        username: String,
    },
}

#[derive(Subcommand)]
enum TokenCommand {
    /// Reads the password from stdin and prints a new token once.
    Issue {
        #[arg(long)]
        username: String,
        #[arg(long)]
        label: String,
    },
    /// Revokes a token by id.
    Revoke { token_id: String },
}

#[derive(Subcommand)]
enum DbCommand {
    /// Applies the embedded migrations.
    Migrate,
}

#[derive(Subcommand)]
enum SiteCommand {
    /// Creates a site from a site model, vocabulary and published packs.
    Create {
        #[arg(long)]
        site: String,
        #[arg(long)]
        site_file: PathBuf,
        #[arg(long)]
        vocabulary: PathBuf,
        /// Published pack as `<ID>@<VERSION>` (repeatable).
        #[arg(long = "pack")]
        packs: Vec<String>,
        /// Admin actor id, as printed by `actor create` (repeatable); must be
        /// registered and not erased.
        #[arg(long = "admin")]
        admins: Vec<String>,
    },
}

#[derive(Subcommand)]
enum EventsCommand {
    /// Verifies a site's hash chain and replays it as an open would,
    /// printing one line per engine segment (how it was checked).
    Verify {
        #[arg(long)]
        site: String,
        /// Also re-executes every older engine segment under the running
        /// engine and prints each event it would decide differently
        /// (informational: the exit code only reflects the chain and the
        /// segments an open re-executes).
        #[arg(long)]
        recheck: bool,
    },
    /// Verifies and replays a site's events.
    Replay {
        #[arg(long)]
        site: String,
    },
    /// Lists a site's events.
    Show {
        #[arg(long)]
        site: String,
        #[arg(long)]
        from: Option<i64>,
    },
}

#[derive(Subcommand)]
enum ActorCommand {
    /// Registers an actor and prints its id.
    Create {
        #[arg(long)]
        name: Option<String>,
        #[arg(long)]
        contact: Option<String>,
    },
    /// Erases an actor's personal data.
    Erase { id: String },
}

#[derive(Subcommand)]
enum PackCommand {
    /// Validate pack directories; prints every issue, exits 1 on any.
    Validate {
        #[arg(required = true)]
        dirs: Vec<PathBuf>,
        #[arg(long, default_value = "packs/_vocabulary/hazards.toml")]
        vocabulary: PathBuf,
    },
    /// Publishes a pack directory to the database; prints `<id>@<version> <hash>`.
    Publish { dir: PathBuf },
}

#[derive(Subcommand)]
enum ScenarioCommand {
    /// Run scenario files; prints one line per step, exits 1 on any failure.
    /// With `--database-url` every step is recorded in the event store and a
    /// final `replay` step verifies the site re-opens to the same state.
    ///
    /// WARNING: a recorded run signs every signable step (transitions,
    /// control confirmations, overrides, pack activations) on the scenario
    /// actors' behalf WITHOUT re-authenticating anyone: the signatures it
    /// writes are fabricated. Use it for scenarios and testing only, never
    /// against a store holding real sites.
    Run {
        #[arg(required = true)]
        files: Vec<PathBuf>,
    },
}

/// Returns true when every pack loads and validates.
fn pack_validate(dirs: &[PathBuf], vocabulary: &Path) -> Result<bool> {
    let vocab = load_vocabulary(vocabulary)
        .with_context(|| format!("loading vocabulary {}", vocabulary.display()))?;
    let mut ok = true;
    let mut packs = Vec::new();
    for dir in dirs {
        match load_pack(dir) {
            Ok(p) => packs.push(p),
            Err(e) => {
                println!("FAIL {e}");
                ok = false;
            }
        }
    }
    if let Err(issues) = PackSet::new(packs, &vocab, vec![]) {
        for issue in issues {
            println!("FAIL {issue}");
        }
        ok = false;
    }
    if ok {
        for dir in dirs {
            println!("ok   {}", dir.display());
        }
    }
    Ok(ok)
}

/// Prints one scenario's report (or error); returns true when it passed.
fn print_report(file: &Path, result: Result<ScenarioReport, ScenarioError>) -> bool {
    match result {
        Ok(report) => {
            println!("{} ({})", report.name, file.display());
            for s in &report.steps {
                let tag = if s.ok { "ok  " } else { "FAIL" };
                println!("  {tag} step {}: {}", s.index, s.detail);
            }
            report.passed()
        }
        Err(e) => {
            println!("FAIL {}: {e}", file.display());
            false
        }
    }
}

/// Returns true when every scenario loads and every step passes.
fn scenario_run(files: &[PathBuf]) -> bool {
    let mut ok = true;
    for file in files {
        ok &= print_report(file, run_scenario(file));
    }
    ok
}

/// Like [`scenario_run`], but recorded through the event store at `url`.
fn scenario_run_recorded(url: &str, files: &[PathBuf]) -> Result<bool> {
    let rt = tokio::runtime::Runtime::new()?;
    rt.block_on(async {
        let store = Store::connect(url).await?;
        let mut ok = true;
        for file in files {
            ok &= print_report(file, run_scenario_recorded(file, &store).await);
        }
        Ok(ok)
    })
}

/// Outcome of a command: prints and exit code.
enum Done {
    Ok,
    Failed,
}

/// Runs a store subcommand on a fresh tokio runtime; prints its output.
fn run_store(cli: Cli) -> Result<Done> {
    let env_url = std::env::var("PERMO_DATABASE_URL").ok();
    let url = store_cmd::database_url(cli.database_url.as_deref(), env_url.as_deref())?;
    let rt = tokio::runtime::Runtime::new()?;
    let out = rt.block_on(async {
        let store = Store::connect(&url).await?;
        let clock: Arc<dyn Clock> = Arc::new(SystemClock);
        match cli.command {
            Command::Db {
                command: DbCommand::Migrate,
            } => store_cmd::db_migrate(&store).await,
            Command::Pack {
                command: PackCommand::Publish { dir },
            } => store_cmd::pack_publish(&store, clock.as_ref(), &dir).await,
            Command::Site {
                command:
                    SiteCommand::Create {
                        site,
                        site_file,
                        vocabulary,
                        packs,
                        admins,
                    },
            } => {
                store_cmd::site_create(
                    &store,
                    clock,
                    &site,
                    &site_file,
                    &vocabulary,
                    &packs,
                    &admins,
                )
                .await
            }
            Command::Events {
                command: EventsCommand::Verify { site, recheck },
            } => store_cmd::events_verify(&store, &site, recheck).await,
            Command::Events {
                command: EventsCommand::Replay { site },
            } => store_cmd::events_replay(&store, clock, &site).await,
            Command::Events {
                command: EventsCommand::Show { site, from },
            } => store_cmd::events_show(&store, &site, from).await,
            Command::Actor {
                command: ActorCommand::Create { name, contact },
            } => {
                store_cmd::actor_create(&store, clock.as_ref(), name.as_deref(), contact.as_deref())
                    .await
            }
            Command::Actor {
                command: ActorCommand::Erase { id },
            } => store_cmd::actor_erase(&store, clock.as_ref(), &id).await,
            Command::Account {
                command: AccountCommand::Create { actor, username },
            } => {
                let mut stdin = std::io::stdin().lock();
                store_cmd::account_create(&store, clock.as_ref(), &actor, &username, &mut stdin)
                    .await
            }
            Command::Token {
                command: TokenCommand::Issue { username, label },
            } => {
                let mut stdin = std::io::stdin().lock();
                store_cmd::token_issue(&store, clock.as_ref(), &username, &label, &mut stdin).await
            }
            Command::Token {
                command: TokenCommand::Revoke { token_id },
            } => store_cmd::token_revoke(&store, clock.as_ref(), &token_id).await,
            _ => Err(anyhow::anyhow!("not a store command")),
        }
    });
    match out {
        Ok(text) => {
            if !text.is_empty() {
                println!("{text}");
            }
            Ok(Done::Ok)
        }
        Err(e) => {
            eprintln!("error: {e:#}");
            Ok(Done::Failed)
        }
    }
}

/// A test-only engine variant (its version ends in `-test`) must never serve
/// a real database: it would record an `EngineUpgraded` to a version no
/// release knows.
fn refuse_test_engine(version: &str) -> Result<()> {
    if version.ends_with("-test") {
        anyhow::bail!(
            "this build runs the test-only engine variant {version}; it must never serve a \
             real database (it would upgrade the sites to an engine no release knows). \
             Use a release build"
        );
    }
    Ok(())
}

/// Loads the configuration and runs the server on a fresh tokio runtime.
fn serve(config: &Path, database_url: Option<String>) -> Result<Done> {
    refuse_test_engine(permo_events::ENGINE_VERSION)?;
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();
    let mut cfg = permo_server::ServerConfig::load(config)
        .with_context(|| format!("loading configuration {}", config.display()))?;
    if let Some(url) = database_url {
        cfg.database_url = url;
    }
    let rt = tokio::runtime::Runtime::new()?;
    rt.block_on(permo_server::serve(cfg))?;
    Ok(Done::Ok)
}

fn run(cli: Cli) -> Result<Done> {
    let ok = |b: bool| if b { Done::Ok } else { Done::Failed };
    match cli.command {
        Command::Serve { config } => serve(&config, cli.database_url),
        Command::Openapi => {
            println!("{}", permo_server::openapi::document_json()?);
            Ok(Done::Ok)
        }
        Command::Pack {
            command: PackCommand::Validate { dirs, vocabulary },
        } => pack_validate(&dirs, &vocabulary).map(ok),
        Command::Scenario {
            command: ScenarioCommand::Run { files },
        } => match cli.database_url.as_deref() {
            Some(url) => scenario_run_recorded(url, &files).map(ok),
            None => Ok(ok(scenario_run(&files))),
        },
        _ => run_store(cli),
    }
}

fn main() -> ExitCode {
    match run(Cli::parse()) {
        Ok(Done::Ok) => ExitCode::SUCCESS,
        Ok(Done::Failed) => ExitCode::FAILURE,
        Err(e) => {
            eprintln!("error: {e:#}");
            match e.downcast_ref::<UsageError>() {
                Some(u) => ExitCode::from(u.exit_code()),
                None => ExitCode::FAILURE,
            }
        }
    }
}
