use serde_json::{Value, json};
use std::{
    fs,
    os::unix::fs::symlink,
    process::{Command, Output, Stdio},
    thread,
    time::{Duration, Instant},
};
use tempfile::{TempDir, tempdir};

struct Project(TempDir);

impl Project {
    fn new() -> Self {
        let temp = tempdir().unwrap();
        fs::create_dir(temp.path().join("project")).unwrap();
        Self(temp)
    }

    fn write(&self, name: &str, value: &str) {
        fs::write(self.0.path().join("project").join(name), value).unwrap();
    }

    fn cmd(&self) -> Command {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_juggler"));
        cmd.current_dir(self.0.path().join("project"))
            .env("XDG_STATE_HOME", self.0.path().join("state"));
        cmd
    }

    fn run(&self, args: &[&str]) -> Output {
        self.cmd().args(args).output().unwrap()
    }

    fn ok(&self, args: &[&str]) -> Value {
        let out = self.run(args);
        assert!(
            out.status.success(),
            "{args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        serde_json::from_slice(&out.stdout).unwrap()
    }

    fn fails(&self, args: &[&str]) {
        assert!(!self.run(args).status.success(), "{args:?}");
    }

    fn running(&self, name: &str) -> Value {
        let until = Instant::now() + Duration::from_secs(5);
        loop {
            let response = self.run(&["recall", name]);
            if response.status.success() {
                let v: Value = serde_json::from_slice(&response.stdout).unwrap();
                if v["item"]["status"] == "running" {
                    return v;
                }
            }
            assert!(Instant::now() < until, "job did not start");
            thread::sleep(Duration::from_millis(10));
        }
    }
}

#[test]
fn guarded_write_latches_changes_and_hides_stale_text() {
    let p = Project::new();
    p.write("a", "AAAA");
    p.write("b", "BBBB");
    p.ok(&["watch", "a", "a"]);
    p.ok(&["watch", "b", "b"]);
    let old = p.ok(&[
        "record",
        "contract",
        "private-result",
        "--on",
        "a",
        "--on",
        "b",
    ]);
    let cursor = old["cursor"].as_str().unwrap();
    assert_eq!(p.ok(&["delta", cursor])["changes"], json!([]));
    p.write("b", "CCCC");
    p.fails(&["record", "contract", "new", "--on", "b", "--since", cursor]);
    p.write("b", "BBBB");
    let changes = p.ok(&["delta", cursor]);
    assert_eq!(changes["changes"].as_array().unwrap().len(), 2);
    let stale = p.ok(&["recall", "contract"]);
    assert_eq!(stale["item"]["status"], "stale");
    assert_eq!(stale["item"]["invalidated_by"], "b");
    assert!(stale["item"].get("text").is_none());
    assert!(!p.ok(&["replay"]).to_string().contains("private-result"));
    p.fails(&["forget", "b"]);
    p.ok(&[
        "record",
        "contract",
        "reran",
        "--on",
        "b",
        "--since",
        stale["cursor"].as_str().unwrap(),
    ]);
    assert_eq!(p.ok(&["recall", "contract"])["item"]["text"], "reran");
}

#[test]
fn budget_is_exact_and_warnings_survive_it() {
    let p = Project::new();
    p.ok(&["record", "note", "🟡"]);
    p.ok(&["pin", "goal", "keep me"]);
    p.ok(&["watch", "missing", "absent"]);
    let snapshot = p.ok(&["snapshot", "--budget", "1"]);
    assert_eq!(snapshot["omitted"], 1);
    assert_eq!(snapshot["over_budget"], true);
    assert_eq!(snapshot["items"][0]["name"], "goal");
    assert_eq!(snapshot["items"][1]["status"], "unavailable");
    assert_eq!(
        p.ok(&["explain", "--budget", "1"])["decisions"][2]["reason"],
        "budget"
    );
    let full = p.ok(&["snapshot"]);
    assert_eq!(full["bytes"], full["items"].to_string().len());
    assert_eq!(
        p.ok(&["snapshot", "--budget", &full["bytes"].to_string()])["omitted"],
        0
    );
    p.fails(&["archive", "goal"]);
}

#[test]
fn cursors_are_scoped_and_deletions_are_visible() {
    let p = Project::new();
    let v = p.ok(&["record", "a", "memo"]);
    let c = v["cursor"].as_str().unwrap();
    p.ok(&["archive", "a"]);
    assert_eq!(p.ok(&["snapshot"])["items"], json!([]));
    assert_eq!(p.ok(&["delta", c])["changes"][0]["status"], "dormant");
    assert_eq!(p.ok(&["recall", "a"])["item"]["text"], "memo");
    p.ok(&["restore", "a"]);
    p.fails(&["--session", "other", "delta", c]);
    p.fails(&["--session", "other", "recall", "a"]);
    assert_eq!(p.ok(&["focus", "other"])["items"], json!([]));
    p.fails(&["delta", c]);
    p.ok(&["focus", "main"]);
    p.ok(&["forget", "a"]);
    assert_eq!(p.ok(&["delta", c])["changes"][0]["status"], "forgotten");
    p.fails(&["delta", &format!("{c}0000")]);
    p.fails(&["delta", "bad"]);
}

#[test]
fn watch_rejects_escapes_and_redacts_contents() {
    let p = Project::new();
    let top = p.0.path();
    p.write("file", "private-sentinel");
    p.ok(&["watch", "w", "file"]);
    p.ok(&["record", "result", "ok", "--on", "w"]);
    p.fails(&["watch", "bad", "../other"]);
    p.fails(&["watch", "bad", "/etc/passwd"]);
    p.fails(&["watch", "w", "elsewhere"]);
    fs::rename(top.join("project/file"), top.join("outside")).unwrap();
    symlink("../outside", top.join("project/file")).unwrap();
    assert_eq!(p.ok(&["recall", "w"])["item"]["status"], "unavailable");
    assert_eq!(p.ok(&["recall", "result"])["item"]["status"], "stale");
    for file in fs::read_dir(top.join("state/juggler")).unwrap() {
        let data = fs::read(file.unwrap().path()).unwrap();
        assert!(!String::from_utf8_lossy(&data).contains("private-sentinel"));
    }
}

#[test]
fn progress_and_oversized_inputs_are_never_evidence() {
    let p = Project::new();
    fs::File::create(p.0.path().join("project/log"))
        .unwrap()
        .set_len(17 * 1024 * 1024)
        .unwrap();
    assert_eq!(
        p.ok(&["watch", "large", "log"])["item"]["status"],
        "too_large"
    );
    p.fails(&["record", "a", "ok", "--on", "large"]);
    let v = p.ok(&["watch", "log", "log", "--progress"]);
    assert_eq!(v["item"]["bytes"], 17 * 1024 * 1024);
    p.fails(&["run", "test", "--on", "log", "--", "true"]);
    let c = v["cursor"].as_str().unwrap();
    assert_eq!(p.ok(&["wait", c, "--timeout", "0"])["timed_out"], true);
    p.write("log", "short");
    assert_eq!(p.ok(&["wait", c, "--timeout", "0"])["timed_out"], false);
    p.fails(&["wait", c, "--timeout", "301"]);
}

#[test]
fn subprocess_preserves_streams_and_exit() {
    let p = Project::new();
    let out = p.run(&[
        "run",
        "test",
        "--",
        "sh",
        "-c",
        "echo sentinel; echo oops >&2; exit 17",
    ]);
    assert_eq!(out.status.code(), Some(17));
    assert_eq!(out.stdout, b"sentinel\n");
    assert_eq!(out.stderr, b"oops\n");
    let brief = p.run(&["brief"]);
    assert!(brief.status.success());
    let text = String::from_utf8(brief.stdout).unwrap();
    assert!(text.contains("failed") && !text.contains("sentinel"));
    p.fails(&["run", "test", "--", "absent-command-9f4f3"]);
    assert_eq!(p.ok(&["recall", "test"])["item"]["status"], "interrupted");
}

#[test]
fn wait_for_specific_job_skips_unrelated_changes() {
    let p = Project::new();
    p.write("file", "v1");
    p.ok(&["watch", "src", "file"]);
    let mut child = p
        .cmd()
        .args([
            "run",
            "check",
            "--on",
            "src",
            "--",
            "sh",
            "-c",
            "read line || exit 0",
        ])
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    let started = p.running("check");
    let c = started["cursor"].as_str().unwrap();
    p.fails(&["run", "check", "--", "true"]);
    p.ok(&["record", "unrelated", "note"]);
    p.write("file", "v2");
    let pending = p.ok(&["wait", c, "--job", "check", "--timeout", "0"]);
    assert_eq!(pending["timed_out"], true);
    let handle = thread::spawn(move || {
        thread::sleep(Duration::from_millis(100));
        drop(child.stdin.take());
        child.wait().unwrap()
    });
    let done = p.ok(&["wait", c, "--job", "check", "--timeout", "5"]);
    assert!(handle.join().unwrap().success());
    assert_eq!(done["timed_out"], false);
    assert_eq!(done["job"]["status"], "stale");
    assert_eq!(done["job"]["exit"], 0);
}

#[test]
fn lost_wrapper_cannot_leave_a_permanent_running_status() {
    let p = Project::new();
    let mut child = p
        .cmd()
        .args(["run", "check", "--", "sh", "-c", "read line"])
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    p.running("check");
    child.kill().unwrap();
    drop(child.stdin.take());
    child.wait().unwrap();
    assert_eq!(p.ok(&["recall", "check"])["item"]["status"], "interrupted");
}

#[test]
fn jobs_finish_in_their_original_focus() {
    let p = Project::new();
    let mut job = p
        .cmd()
        .args(["run", "build", "--", "sh", "-c", "read x || exit 0"])
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    p.running("build");
    p.ok(&["focus", "other"]);
    drop(job.stdin.take());
    assert!(job.wait().unwrap().success());
    assert_eq!(p.ok(&["snapshot"])["items"], json!([]));
    assert_eq!(p.ok(&["focus", "main"])["items"][0]["status"], "passed");
}

#[test]
fn concurrent_writers_keep_independent_notes() {
    let p = Project::new();
    let jobs: Vec<_> = (0..12)
        .map(|i| {
            p.cmd()
                .args(["record", &format!("k{i}"), "note"])
                .stdout(Stdio::null())
                .spawn()
                .unwrap()
        })
        .collect();
    for mut job in jobs {
        assert!(job.wait().unwrap().success());
    }
    assert_eq!(p.ok(&["snapshot"])["items"].as_array().unwrap().len(), 12);
}

#[test]
fn codex_adapter_passes_context_as_data_without_shell_expansion() {
    use std::os::unix::fs::PermissionsExt;
    let p = Project::new();
    let fake = p.0.path().join("agent");
    let sh = Command::new("sh")
        .args(["-c", "command -v sh"])
        .output()
        .unwrap();
    let path = String::from_utf8(sh.stdout).unwrap();
    fs::write(
        &fake,
        format!("#!{}\nprintf '%s\\n' \"$@\"\ncat\nexit 7\n", path.trim()),
    )
    .unwrap();
    fs::set_permissions(&fake, fs::Permissions::from_mode(0o700)).unwrap();
    p.ok(&["record", "memo", "$(touch surprise)"]);
    let out = p.run(&[
        "codex",
        "--agent",
        fake.to_str().unwrap(),
        "--live",
        "task",
        "--",
        "--json",
    ]);
    assert_eq!(out.status.code(), Some(7));
    let text = String::from_utf8(out.stdout).unwrap();
    assert!(text.contains("juggler_local.args=") && text.contains("--read-only"));
    assert!(text.contains("$(touch surprise)") && text.contains("cursor") && text.contains("task"));
    assert!(!p.0.path().join("project/surprise").exists());
}

#[test]
fn tree_tracks_membership_content_and_refuses_nested_links() {
    let p = Project::new();
    let dir = p.0.path().join("project/src");
    fs::create_dir_all(dir.join("nested")).unwrap();
    p.write("src/nested/a", "original");
    assert_eq!(p.ok(&["tree", "source", "src"])["item"]["bytes"], 8);
    let check = || {
        assert!(
            p.run(&["run", "check", "--on", "source", "--", "true"])
                .status
                .success()
        )
    };
    let stale = || assert_eq!(p.ok(&["recall", "check"])["item"]["status"], "stale");
    check();
    p.write("src/nested/a", "modified");
    stale();
    check();
    p.write("src/empty", "");
    stale();
    check();
    fs::remove_file(dir.join("empty")).unwrap();
    stale();
    check();
    symlink("nested/a", dir.join("link")).unwrap();
    stale();
    assert_eq!(p.ok(&["recall", "source"])["item"]["status"], "unavailable");
    p.fails(&["run", "check", "--on", "source", "--", "true"]);
}

#[test]
fn wait_next_cannot_return_a_previous_success() {
    let p = Project::new();
    let empty = p.ok(&["snapshot"]);
    assert_eq!(
        p.ok(&[
            "wait",
            empty["cursor"].as_str().unwrap(),
            "--job",
            "build",
            "--next",
            "--timeout",
            "0"
        ])["timed_out"],
        true
    );
    assert!(p.run(&["run", "build", "--", "true"]).status.success());
    let previous = p.ok(&["snapshot"]);
    let cursor = previous["cursor"].as_str().unwrap();
    let wait = ["wait", cursor, "--job", "build", "--next", "--timeout", "0"];
    p.ok(&["record", "other", "irrelevant"]);
    assert_eq!(p.ok(&wait)["timed_out"], true);
    p.fails(&["run", "build", "--", "false"]);
    assert_eq!(p.ok(&wait)["job"]["status"], "failed");
}
