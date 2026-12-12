//! Open below a pinned root. Never follow links, even during a rename.
use std::{
    fs::File,
    io::{Read, copy},
    os::unix::fs::MetadataExt,
    path::{Component, Path},
};

use anyhow::{Result, ensure};
use rustix::fs::{Dir, Mode, OFlags, ResolveFlags, openat2};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

const MAX_BYTES: u64 = 16 * 1024 * 1024;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum Reading {
    Unavailable,
    TooLarge,
    Changing,
    Content {
        bytes: u64,
        hash: String,
    },
    Progress {
        bytes: u64,
        modified: (i64, i64),
        inode: u64,
    },
}

impl Reading {
    pub fn status(&self) -> &'static str {
        match self {
            Self::Unavailable => "unavailable",
            Self::TooLarge => "too_large",
            Self::Changing => "changing",
            _ => "watching",
        }
    }

    pub fn bytes(&self) -> Option<u64> {
        match self {
            Self::Content { bytes, .. } | Self::Progress { bytes, .. } => Some(*bytes),
            _ => None,
        }
    }
}

pub fn validate(path: &str) -> Result<()> {
    ensure!(
        !path.is_empty()
            && path.len() <= 1024
            && !path.chars().any(char::is_control)
            && Path::new(path)
                .components()
                .all(|c| matches!(c, Component::Normal(_))),
        "use a relative path below the project root without dot components"
    );
    Ok(())
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Source {
    File,
    Progress,
    Tree,
}

pub fn read(root: &File, path: &str, source: Source) -> Reading {
    observe(root, path, source).unwrap_or(Reading::Unavailable)
}

fn open(root: &File, path: &Path) -> Result<File> {
    Ok(File::from(openat2(
        root,
        path,
        OFlags::RDONLY | OFlags::NONBLOCK | OFlags::CLOEXEC | OFlags::NOCTTY,
        Mode::empty(),
        ResolveFlags::BENEATH | ResolveFlags::NO_SYMLINKS | ResolveFlags::NO_XDEV,
    )?))
}

fn observe(root: &File, path: &str, source: Source) -> Result<Reading> {
    validate(path)?;
    let file = open(root, Path::new(path))?;
    let meta = file.metadata()?;
    match source {
        Source::Tree => ensure!(meta.is_dir(), "expected directory"),
        _ => ensure!(meta.is_file(), "expected regular file"),
    }
    if source == Source::Progress {
        return Ok(Reading::Progress {
            bytes: meta.len(),
            modified: (meta.mtime(), meta.mtime_nsec()),
            inode: meta.ino(),
        });
    }
    let mut scan = Scan::default();
    if let Some(problem) = scan.visit(&file, 0)? {
        return Ok(problem);
    }
    Ok(Reading::Content {
        bytes: scan.bytes,
        hash: format!("{:x}", scan.digest.finalize()),
    })
}

#[derive(Default)]
struct Scan {
    digest: Sha256,
    bytes: u64,
    entries: usize,
}

impl Scan {
    // Length-prefixed names and file bodies, with mode bits and child counts,
    // distinguish empty files, renames and all directory boundaries.
    fn visit(&mut self, file: &File, depth: usize) -> Result<Option<Reading>> {
        use std::{ffi::OsStr, os::unix::ffi::OsStrExt};
        let meta = file.metadata()?;
        self.digest.update(meta.mode().to_le_bytes());
        if meta.is_dir() {
            if depth >= 32 {
                return Ok(Some(Reading::TooLarge));
            }
            let mut names = Vec::new();
            for entry in Dir::read_from(file)? {
                let entry = entry?;
                let name = entry.file_name().to_bytes();
                if name == b"." || name == b".." {
                    continue;
                }
                self.entries += 1;
                if self.entries > 4096 {
                    return Ok(Some(Reading::TooLarge));
                }
                names.push(name.to_vec());
            }
            names.sort_unstable();
            self.digest.update((names.len() as u64).to_le_bytes());
            for name in names {
                self.digest.update((name.len() as u64).to_le_bytes());
                self.digest.update(&name);
                let child = open(file, Path::new(OsStr::from_bytes(&name)))?;
                if let Some(problem) = self.visit(&child, depth + 1)? {
                    return Ok(Some(problem));
                }
            }
        } else {
            ensure!(meta.is_file(), "expected regular file");
            let size = meta.len();
            if size > MAX_BYTES - self.bytes {
                return Ok(Some(Reading::TooLarge));
            }
            self.digest.update(size.to_le_bytes());
            if copy(&mut file.take(size + 1), &mut self.digest)? != size {
                return Ok(Some(Reading::Changing));
            }
            self.bytes += size;
        }
        let after = file.metadata()?;
        if (meta.ctime(), meta.ctime_nsec()) != (after.ctime(), after.ctime_nsec()) {
            return Ok(Some(Reading::Changing));
        }
        Ok(None)
    }
}
