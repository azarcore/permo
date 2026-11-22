//! `permo` command line: pack validation and scenario runner.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use anyhow::{Context, Result};
use clap::{Parser, Subcommand};
use permo_cli::scenario::run_scenario;
use permo_pack::{PackSet, load_pack, load_vocabulary};

#[derive(Parser)]
#[command(name = "permo", about = "Permo permit-to-work engine tools")]
struct Cli {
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
}

#[derive(Subcommand)]
enum ScenarioCommand {
    /// Run scenario files; prints one line per step, exits 1 on any failure.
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

/// Returns true when every scenario loads and every step passes.
fn scenario_run(files: &[PathBuf]) -> bool {
    let mut ok = true;
    for file in files {
        match run_scenario(file) {
            Ok(report) => {
                println!("{} ({})", report.name, file.display());
                for s in &report.steps {
                    let tag = if s.ok { "ok  " } else { "FAIL" };
                    println!("  {tag} step {}: {}", s.index, s.detail);
                }
                ok &= report.passed();
            }
            Err(e) => {
                println!("FAIL {}: {e}", file.display());
                ok = false;
            }
        }
    }
    ok
}

fn run(cli: Cli) -> Result<bool> {
    match cli.command {
        Command::Pack {
            command: PackCommand::Validate { dirs, vocabulary },
        } => pack_validate(&dirs, &vocabulary),
        Command::Scenario {
            command: ScenarioCommand::Run { files },
        } => Ok(scenario_run(&files)),
    }
}

fn main() -> ExitCode {
    match run(Cli::parse()) {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(e) => {
            eprintln!("error: {e:#}");
            ExitCode::FAILURE
        }
    }
}
