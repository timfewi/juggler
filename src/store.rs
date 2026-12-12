use std::{
    env,
    fs::{self, DirBuilder, File, OpenOptions, TryLockError},
    os::unix::{
        ffi::OsStrExt,
        fs::{DirBuilderExt, MetadataExt, OpenOptionsExt},
    },
    path::PathBuf,
    sync::Arc,
    time::Duration,
};

use anyhow::{Context, Result, ensure};
use rusqlite::{Connection, OpenFlags, OptionalExtension, TransactionBehavior};
use sha2::{Digest, Sha256};

use crate::board::{Board, name_ok};

#[derive(Clone)]
pub struct Store {
    pub root: Arc<File>,
    pub path: PathBuf,
    database: PathBuf,
}

impl Store {
    pub fn open(path: PathBuf, session: &str) -> Result<Self> {
        name_ok(session)?;
        let path = path.canonicalize().context("project root")?;
        ensure!(path.is_dir(), "expected a project directory");
        let root = Arc::new(File::open(&path)?);
        let state = env::var_os("XDG_STATE_HOME")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .or_else(|| env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/state")))
            .context("set XDG_STATE_HOME or HOME")?
            .join("juggler");
        ensure!(state.is_absolute(), "state path must be absolute");
        DirBuilder::new()
            .mode(0o700)
            .recursive(true)
            .create(&state)?;
        let meta = fs::symlink_metadata(&state)?;
        ensure!(
            meta.is_dir()
                && meta.mode() & 0o077 == 0
                && meta.uid() == rustix::process::geteuid().as_raw(),
            "use an owner-only Juggler state directory (0700)"
        );
        let digest = Sha256::new()
            .chain_update(path.as_os_str().as_bytes())
            .chain_update([0])
            .chain_update(session.as_bytes())
            .finalize();
        let database = state.join(format!("{digest:x}.sqlite3"));
        let conn = Connection::open_with_flags(
            &database,
            OpenFlags::SQLITE_OPEN_READ_WRITE
                | OpenFlags::SQLITE_OPEN_CREATE
                | OpenFlags::SQLITE_OPEN_NOFOLLOW,
        )?;
        conn.busy_timeout(Duration::from_secs(10))?;
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS boards (name TEXT PRIMARY KEY, body TEXT NOT NULL);
            CREATE TABLE IF NOT EXISTS current (id INTEGER PRIMARY KEY, name TEXT NOT NULL);
            INSERT OR IGNORE INTO current VALUES (1, 'main');",
        )?;
        Ok(Self {
            root,
            path,
            database,
        })
    }

    // Owned by the wrapper, never inherited by its child. A killed wrapper
    // releases this lock, even if it cannot record the final exit code.
    pub fn job_lock(&self, id: &str, name: &str) -> Result<Option<File>> {
        name_ok(name)?;
        let lock = self.database.with_extension(format!("{id}-{name}.lock"));
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .mode(0o600)
            .open(lock)?;
        match file.try_lock() {
            Ok(()) => Ok(Some(file)),
            Err(TryLockError::WouldBlock) => Ok(None),
            Err(TryLockError::Error(e)) => Err(e.into()),
        }
    }

    pub fn access<T>(
        &self,
        focus: Option<&str>,
        select: bool,
        action: impl FnOnce(&mut Board) -> Result<T>,
    ) -> Result<T> {
        let mut conn = Connection::open_with_flags(
            &self.database,
            OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NOFOLLOW,
        )?;
        conn.busy_timeout(Duration::from_secs(10))?;
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let name = match focus {
            Some(s) => {
                name_ok(s)?;
                s.to_owned()
            }
            None => tx.query_row("SELECT name FROM current WHERE id=1", [], |r| r.get(0))?,
        };
        let raw: Option<String> = tx
            .query_row("SELECT body FROM boards WHERE name=?1", [&name], |r| {
                r.get(0)
            })
            .optional()?;
        let mut board: Board = match &raw {
            Some(data) => serde_json::from_str(data)?,
            None => {
                let id = tx.query_row("SELECT lower(hex(randomblob(12)))", [], |r| r.get(0))?;
                Board::new(id, name.clone())
            }
        };
        let id = board.id.clone();
        let before = board.cursor();
        board.refresh(&self.root, |key| Ok(self.job_lock(&id, key)?.is_some()))?;
        // Persist observed invalidations even when a guarded write is refused.
        // Board operations validate every precondition before mutating.
        let result = action(&mut board);
        if raw.is_none() || board.cursor() != before {
            tx.execute(
                "INSERT OR REPLACE INTO boards VALUES (?1, ?2)",
                [&name, &serde_json::to_string(&board)?],
            )?;
        }
        if select && result.is_ok() {
            tx.execute("UPDATE current SET name=?1 WHERE id=1", [&name])?;
        }
        tx.commit()?;
        result
    }
}
