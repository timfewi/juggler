//! A focus is a bounded set of current facts and a value-free journal.
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    fs::File,
    time::{SystemTime, UNIX_EPOCH},
};

use anyhow::{Result, bail, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::files::{self, Reading, Source};

const HISTORY: usize = 1024;
const MAX_ENTRIES: usize = 128;
const MAX_WATCHES: usize = 24;
pub const DEFAULT_BUDGET: usize = 4096;

pub fn name_ok(name: &str) -> Result<()> {
    ensure!(
        (1..=64).contains(&name.len())
            && name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"_-.".contains(&b)),
        "names must be 1–64 ASCII letters, digits, dots, underscores or hyphens"
    );
    Ok(())
}

#[derive(Serialize, Deserialize)]
pub struct Board {
    pub id: String,
    pub focus: String,
    revision: u64,
    entries: BTreeMap<String, Entry>,
    events: VecDeque<Event>,
}

#[derive(Serialize, Deserialize)]
struct Event {
    revision: u64,
    time: u64,
    name: String,
    status: String,
    bytes: usize,
}

#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
struct Entry {
    revision: u64,
    dormant: bool,
    invalidated_by: Option<String>,
    kind: Kind,
}

#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
enum Kind {
    Note {
        text: String,
        pinned: bool,
        on: BTreeSet<String>,
    },
    Watch {
        path: String,
        source: Source,
        reading: Reading,
    },
    Job {
        started: u64,
        exit: Option<i32>,
        running: bool,
        on: BTreeSet<String>,
    },
}

impl Entry {
    fn running(&self) -> bool {
        matches!(self.kind, Kind::Job { running: true, .. })
    }

    fn status(&self) -> &'static str {
        match &self.kind {
            Kind::Job { running: true, .. } => "running",
            _ if self.invalidated_by.is_some() => "stale",
            Kind::Note { pinned: true, .. } => "pinned",
            Kind::Note { .. } => "active",
            Kind::Watch { reading, .. } => reading.status(),
            Kind::Job { exit: Some(0), .. } => "passed",
            Kind::Job { exit: Some(_), .. } => "failed",
            Kind::Job { exit: None, .. } => "interrupted",
        }
    }

    fn priority(&self) -> u8 {
        match self.status() {
            "pinned" => 0,
            "stale" | "failed" | "interrupted" | "unavailable" | "too_large" | "changing" => 1,
            "running" | "passed" => 2,
            "active" => 3,
            _ => 4,
        }
    }

    fn view(&self, name: &str) -> Value {
        let mut v = json!({"name":name, "status":self.status(), "rev":self.revision});
        if self.dormant {
            v["dormant"] = json!(true);
        }
        if let Some(dep) = &self.invalidated_by {
            v["invalidated_by"] = json!(dep);
        }
        match &self.kind {
            Kind::Note { text, .. } if self.invalidated_by.is_none() => v["text"] = json!(text),
            Kind::Watch { reading, .. } => {
                if let Some(n) = reading.bytes() {
                    v["bytes"] = json!(n);
                }
            }
            Kind::Job {
                exit: Some(code), ..
            } => v["exit"] = json!(code),
            _ => {}
        }
        match &self.kind {
            Kind::Note { on, .. } | Kind::Job { on, .. } if !on.is_empty() => v["on"] = json!(on),
            _ => {}
        }
        v
    }
}

impl Board {
    pub fn new(id: String, focus: String) -> Self {
        Self {
            id,
            focus,
            revision: 0,
            entries: BTreeMap::new(),
            events: VecDeque::new(),
        }
    }

    pub fn cursor(&self) -> String {
        format!("{}.{}", self.id, self.revision)
    }

    fn since(&self, cursor: &str) -> Result<u64> {
        let Some((id, number)) = cursor.split_once('.') else {
            bail!("invalid cursor")
        };
        ensure!(
            id == self.id,
            "cursor belongs to another focus or session; take a snapshot"
        );
        let rev: u64 = number.parse()?;
        ensure!(
            rev <= self.revision && self.revision - rev <= HISTORY as u64,
            "expired or future cursor; take a snapshot"
        );
        Ok(rev)
    }

    fn log(&mut self, name: &str, status: &str, bytes: usize) {
        self.revision += 1;
        if self.events.len() == HISTORY {
            self.events.pop_front();
        }
        self.events.push_back(Event {
            revision: self.revision,
            time: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs(),
            name: name.into(),
            status: status.into(),
            bytes,
        });
    }

    fn put(&mut self, name: &str, mut entry: Entry) {
        entry.revision = self.revision + 1;
        let view = entry.view(name);
        self.log(
            name,
            if entry.dormant {
                "dormant"
            } else {
                entry.status()
            },
            view.to_string().len(),
        );
        self.entries.insert(name.into(), entry);
    }

    fn insert(&mut self, name: &str, kind: Kind) -> Result<()> {
        name_ok(name)?;
        if let Some(old) = self.entries.get(name) {
            ensure!(
                std::mem::discriminant(&old.kind) == std::mem::discriminant(&kind),
                "name already used by another kind of item"
            );
            ensure!(!old.running(), "job still running");
        } else {
            ensure!(
                self.entries.len() < MAX_ENTRIES,
                "focus is full; forget unused items"
            );
        }
        self.put(
            name,
            Entry {
                revision: 0,
                dormant: false,
                invalidated_by: None,
                kind,
            },
        );
        Ok(())
    }

    fn dependencies(&self, on: Vec<String>) -> Result<BTreeSet<String>> {
        for key in &on {
            ensure!(
                matches!(
                    self.entries.get(key).map(|e| &e.kind),
                    Some(Kind::Watch {
                        reading: Reading::Content { .. },
                        ..
                    })
                ),
                "dependencies must be available content watches"
            );
        }
        Ok(on.into_iter().collect())
    }

    pub fn note(
        &mut self,
        name: &str,
        text: String,
        pinned: bool,
        on: Vec<String>,
        since: Option<&str>,
    ) -> Result<()> {
        ensure!(
            !text.trim().is_empty() && text.len() <= 2048,
            "provide 1–2048 bytes of nonblank text"
        );
        let on = self.dependencies(on)?;
        if let Some(cursor) = since {
            let rev = self.since(cursor)?;
            ensure!(
                on.iter().all(|k| self.entries[k].revision <= rev),
                "dependency changed since cursor"
            );
        }
        self.insert(name, Kind::Note { text, pinned, on })
    }

    pub fn watch(&mut self, root: &File, name: &str, path: String, source: Source) -> Result<()> {
        files::validate(&path)?;
        if let Some(existing) = self.entries.get(name) {
            ensure!(
                matches!(&existing.kind, Kind::Watch {path:p, source:m,..} if p == &path && *m == source),
                "name in use; forget it before rebinding"
            );
            return Ok(());
        }
        ensure!(
            self.entries
                .values()
                .filter(|e| matches!(e.kind, Kind::Watch { .. }))
                .count()
                < MAX_WATCHES,
            "watch limit reached"
        );
        let reading = files::read(root, &path, source);
        self.insert(
            name,
            Kind::Watch {
                path,
                source,
                reading,
            },
        )
    }

    pub fn start(&mut self, name: &str, on: Vec<String>) -> Result<()> {
        let on = self.dependencies(on)?;
        self.insert(
            name,
            Kind::Job {
                started: self.revision + 1,
                exit: None,
                running: true,
                on,
            },
        )
    }

    pub fn finish(&mut self, name: &str, code: Option<i32>) -> Result<()> {
        let mut entry = self.entry(name)?;
        let Kind::Job { exit, running, .. } = &mut entry.kind else {
            bail!("job missing")
        };
        *exit = code;
        *running = false;
        self.put(name, entry);
        Ok(())
    }

    fn entry(&self, name: &str) -> Result<Entry> {
        self.entries
            .get(name)
            .cloned()
            .ok_or_else(|| anyhow::anyhow!("unknown item"))
    }

    pub fn refresh(&mut self, root: &File, abandoned: impl Fn(&str) -> Result<bool>) -> Result<()> {
        let mut changes = BTreeSet::new();
        for (name, mut item) in self.entries.clone() {
            if let Kind::Watch {
                path,
                source,
                reading,
            } = &mut item.kind
            {
                let current = files::read(root, path, *source);
                if current != *reading {
                    *reading = current;
                    changes.insert(name.clone());
                    self.put(&name, item);
                }
            } else if item.running() && abandoned(&name)? {
                self.finish(&name, None)?;
            }
        }
        if changes.is_empty() {
            return Ok(());
        }
        for (name, mut item) in self.entries.clone() {
            let on = match &item.kind {
                Kind::Note { on, .. } | Kind::Job { on, .. } => on,
                _ => continue,
            };
            if item.invalidated_by.is_none()
                && let Some(dep) = on.intersection(&changes).next()
            {
                item.invalidated_by = Some(dep.clone());
                self.put(&name, item);
            }
        }
        Ok(())
    }

    pub fn archive(&mut self, name: &str, dormant: bool) -> Result<()> {
        let mut item = self.entry(name)?;
        ensure!(
            !matches!(
                item.kind,
                Kind::Watch { .. } | Kind::Note { pinned: true, .. }
            ) && !item.running(),
            "only ordinary notes and finished jobs can be archived"
        );
        if item.dormant != dormant {
            item.dormant = dormant;
            self.put(name, item);
        }
        Ok(())
    }

    pub fn forget(&mut self, name: &str) -> Result<()> {
        ensure!(!self.entry(name)?.running(), "job still running");
        ensure!(
            !self.entries.values().any(
                |e| matches!(&e.kind, Kind::Note{on,..} | Kind::Job{on,..} if on.contains(name))
            ),
            "watch has dependents; forget them first"
        );
        self.entries.remove(name);
        self.log(name, "forgotten", 0);
        Ok(())
    }

    pub fn job(&self, name: &str, after: Option<&str>) -> Result<Value> {
        name_ok(name)?;
        let Some(item) = self.entries.get(name) else {
            ensure!(after.is_some(), "unknown job");
            return Ok(Value::Null);
        };
        let Kind::Job { started, .. } = item.kind else {
            bail!("expected a job")
        };
        if let Some(cursor) = after
            && started <= self.since(cursor)?
        {
            return Ok(Value::Null);
        }
        Ok(item.view(name))
    }

    pub fn recall(&self, name: &str) -> Result<Value> {
        Ok(json!({"focus":self.focus, "cursor":self.cursor(), "item":self.entry(name)?.view(name)}))
    }

    pub fn snapshot(&self, budget: usize, explain: bool) -> Value {
        let mut order: Vec<_> = self.entries.iter().collect();
        order.sort_by_key(|(_, e)| (e.priority(), std::cmp::Reverse(e.revision)));
        let mut bytes = 2;
        let mut items = Vec::new();
        let mut decisions = Vec::new();
        let mut omitted = 0;
        for (name, item) in order {
            let view = item.view(name);
            let size = view.to_string().len();
            let cost = size + usize::from(!items.is_empty());
            let reason = if item.dormant {
                "dormant"
            } else if item.priority() <= 1 {
                "required"
            } else if bytes + cost <= budget {
                "fits"
            } else {
                "budget"
            };
            if matches!(reason, "fits" | "required") {
                bytes += cost;
                items.push(view);
            } else if reason == "budget" {
                omitted += 1;
            }
            if explain {
                decisions.push(
                    json!({"name":name, "reason":reason, "priority":item.priority(), "bytes":size}),
                );
            }
        }
        let mut result = json!({"focus": self.focus, "cursor":self.cursor(),
            "bytes":bytes, "budget":budget, "over_budget":bytes>budget, "omitted":omitted});
        if explain {
            result["decisions"] = json!(decisions);
        } else {
            result["items"] = json!(items);
        }
        result
    }

    pub fn delta(&self, since: &str) -> Result<Value> {
        let rev = self.since(since)?;
        let mut seen = BTreeSet::new();
        let mut items = Vec::new();
        for event in self.events.iter().rev().take_while(|e| e.revision > rev) {
            let key = &event.name;
            if seen.insert(key) {
                items.push(match self.entries.get(key) {
                    Some(e) if !e.dormant => e.view(key),
                    _ => json!({"name":key, "status":event.status, "rev":event.revision}),
                });
            }
        }
        items.reverse();
        Ok(json!({"focus":self.focus,"cursor":self.cursor(),"changes":items}))
    }

    pub fn replay(&self, limit: usize) -> Value {
        let skip = self.events.len().saturating_sub(limit);
        let events: Vec<_> = self.events.iter().skip(skip).collect();
        json!({"focus":self.focus, "cursor":self.cursor(), "events":events,
            "omitted":self.revision - events.len() as u64})
    }
}
