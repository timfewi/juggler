#![forbid(unsafe_code)]

mod board;
mod codex;
mod files;
mod mcp;
mod store;

use std::{
    path::PathBuf,
    process::{Command, ExitCode},
    time::Duration,
};

use anyhow::{Context, Result, ensure};
use board::DEFAULT_BUDGET;
use clap::{Args, Parser, Subcommand};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};
use store::Store;
use tokio::time::Instant;

#[derive(Parser)]
#[command(version, about)]
struct Cli {
    /// Project directory and working directory for run
    #[arg(long, default_value = ".")]
    root: PathBuf,
    /// Independent namespace inside this project
    #[arg(long, default_value = "default")]
    session: String,
    #[command(subcommand)]
    command: Action,
}

#[derive(Args, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Key {
    /// Short item or focus name
    name: String,
}

#[derive(Args, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Note {
    /// Unique name within the focus
    name: String,
    /// A short, non-sensitive observation
    text: String,
    /// Names of content watches to depend on
    #[arg(long)]
    #[serde(default)]
    on: Vec<String>,
    /// Reject if any dependency has changed after this cursor
    #[arg(long)]
    since: Option<String>,
}

#[derive(Args, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Watch {
    name: String,
    /// Exact, authorized project-relative file path
    path: String,
    /// Track size and timestamps only, for growing logs
    #[arg(long)]
    #[serde(default)]
    progress: bool,
}

#[derive(Args, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Budget {
    /// Soft limit on the UTF-8 bytes of the compact items array (default 4096)
    #[arg(long)]
    budget: Option<usize>,
}

#[derive(Args, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Cursor {
    /// Opaque cursor returned by the last snapshot or delta
    since: String,
}

#[derive(Args, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Wait {
    /// Opaque cursor returned by the last snapshot or delta
    since: String,
    /// Wait for this job to finish, ignoring unrelated progress
    #[arg(long)]
    job: Option<String>,
    /// Only match a job started after the cursor
    #[arg(long, requires = "job")]
    #[serde(default)]
    next: bool,
    /// Timeout in seconds (default 30, maximum 300)
    #[arg(long)]
    timeout: Option<u64>,
}

#[derive(Subcommand)]
enum Action {
    /// Select a persistent focus and return its snapshot
    Focus(Key),
    /// Remember a required instruction or constraint
    Pin(Note),
    /// Record a fact, optionally tied to one or more watches
    Record(Note),
    /// Track a file without returning its contents
    Watch(Watch),
    /// Track a bounded directory recursively, including names and modes
    Tree { name: String, path: String },
    /// Execute a program, track status and forward its output and exit
    Run {
        name: String,
        #[arg(long)]
        on: Vec<String>,
        #[arg(required = true, last = true)]
        command: Vec<String>,
    },
    /// Get ranked items and a cursor
    Snapshot(Budget),
    /// Write a compact handoff suitable for a prompt
    Brief(Budget),
    /// Run codex exec with a fresh brief and optional live tools
    Codex(codex::Codex),
    /// Explain selection and omissions
    Explain(Budget),
    /// Get changes since a cursor
    Delta(Cursor),
    /// Wait for a change or timeout
    Wait(Wait),
    /// Retrieve one item, even if archived
    Recall(Key),
    /// Hide an ordinary note or finished job
    Archive(Key),
    /// Return an archived item to the snapshot
    Restore(Key),
    /// Remove an item, keeping only historical event metadata
    Forget(Key),
    /// Inspect recent transitions without values
    Replay {
        #[arg(long, default_value_t = 50)]
        limit: usize,
    },
    /// Serve Model Context Protocol over stdin and stdout
    Serve {
        /// Allow MCP to register this exact relative path (repeatable)
        #[arg(long)]
        allow: Vec<String>,
        /// Disable tools that modify or switch focus
        #[arg(long)]
        read_only: bool,
    },
}

impl Store {
    fn apply(&self, action: Action) -> Result<Value> {
        use Action::*;
        let target = match &action {
            Focus(k) => Some(k.name.clone()),
            _ => None,
        };
        self.access(target.as_deref(), target.is_some(), |board| {
            let item = match action {
                Focus(_) => return Ok(board.snapshot(DEFAULT_BUDGET, false)),
                Snapshot(b) => return Ok(board.snapshot(b.budget.unwrap_or(DEFAULT_BUDGET), false)),
                Explain(b) => return Ok(board.snapshot(b.budget.unwrap_or(DEFAULT_BUDGET), true)),
                Delta(c) => return board.delta(&c.since),
                Replay { limit } => return Ok(board.replay(limit)),
                Pin(n) => {
                    board.note(&n.name, n.text, true, n.on, n.since.as_deref())?;
                    n.name
                }
                Record(n) => {
                    board.note(&n.name, n.text, false, n.on, n.since.as_deref())?;
                    n.name
                }
                Watch(w) => {
                    let source = if w.progress {
                        files::Source::Progress
                    } else {
                        files::Source::File
                    };
                    board.watch(&self.root, &w.name, w.path, source)?;
                    w.name
                }
                Tree { name, path } => {
                    board.watch(&self.root, &name, path, files::Source::Tree)?;
                    name
                }
                Recall(k) => k.name,
                Archive(k) => {
                    board.archive(&k.name, true)?;
                    k.name
                }
                Restore(k) => {
                    board.archive(&k.name, false)?;
                    k.name
                }
                Forget(k) => {
                    board.forget(&k.name)?;
                    return Ok(
                        json!({"forgotten":k.name, "focus":board.focus, "cursor":board.cursor()}),
                    );
                }
                Brief(_) | Codex(_) | Serve { .. } | Run { .. } | Wait(_) => unreachable!(),
            };
            board.recall(&item)
        })
    }

    async fn dispatch(&self, action: Action) -> Result<Value> {
        let store = self.clone();
        tokio::task::spawn_blocking(move || store.apply(action)).await?
    }

    async fn wait(&self, w: Wait) -> Result<Value> {
        let timeout = w.timeout.unwrap_or(30);
        ensure!(timeout <= 300, "maximum timeout is 300 seconds");
        ensure!(!w.next || w.job.is_some(), "next requires job");
        let end = Instant::now() + Duration::from_secs(timeout);
        let mut pause = Duration::from_millis(250);
        loop {
            let store = self.clone();
            let since = w.since.clone();
            let job = w.job.clone();
            let (mut delta, ready) = tokio::task::spawn_blocking(move || {
                store.access(None, false, |board| {
                    let mut delta = board.delta(&since)?;
                    let ready = if let Some(key) = job {
                        let item = board.job(&key, w.next.then_some(since.as_str()))?;
                        if item.is_null() {
                            return Ok((delta, false));
                        }
                        let done = item["status"] != "running";
                        delta["job"] = item;
                        done
                    } else {
                        delta["cursor"] != since
                    };
                    Ok((delta, ready))
                })
            })
            .await??;
            if ready || Instant::now() >= end {
                delta["timed_out"] = json!(!ready);
                return Ok(delta);
            }
            tokio::time::sleep_until(end.min(Instant::now() + pause)).await;
            pause = (pause * 2).min(Duration::from_secs(2));
        }
    }

    fn run(&self, name: String, on: Vec<String>, command: Vec<String>) -> Result<ExitCode> {
        let (focus, _lock) = self.access(None, false, |board| {
            let lock = self
                .job_lock(&board.id, &name)?
                .context("job already running")?;
            board.start(&name, on)?;
            Ok((board.focus.clone(), lock))
        })?;
        let status = Command::new(&command[0])
            .args(&command[1..])
            .current_dir(&self.path)
            .status();
        let code = status.as_ref().ok().and_then(|s| s.code());
        self.access(Some(&focus), false, |board| board.finish(&name, code))?;
        let status = status.context("could not run command")?;
        use std::os::unix::process::ExitStatusExt;
        Ok(ExitCode::from(
            status
                .code()
                .unwrap_or_else(|| 128 + status.signal().unwrap_or(1)) as u8,
        ))
    }
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<ExitCode> {
    let args = Cli::parse();
    let store = Store::open(args.root, &args.session)?;
    let result = match args.command {
        Action::Serve { allow, read_only } => {
            mcp::serve(store, allow, read_only).await?;
            return Ok(ExitCode::SUCCESS);
        }
        Action::Run { name, on, command } => return store.run(name, on, command),
        Action::Wait(w) => store.wait(w).await?,
        Action::Codex(request) => return codex::run(&store, &args.session, request),
        Action::Brief(b) => {
            println!("{}", codex::brief(&store, b, false)?);
            return Ok(ExitCode::SUCCESS);
        }
        other => store.apply(other)?,
    };
    println!("{result}");
    Ok(ExitCode::SUCCESS)
}
