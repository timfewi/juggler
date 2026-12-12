use std::{
    fs,
    io::{BufRead, BufReader, Write},
    process::{Child, Command, Stdio},
    sync::mpsc::{self, Receiver},
    thread,
    time::Duration,
};

use serde_json::{Value, json};
use tempfile::{TempDir, tempdir};

struct Client {
    child: Child,
    lines: Receiver<String>,
    _root: TempDir,
    seq: u64,
}

impl Client {
    fn new(options: &[&str]) -> Self {
        let root = tempdir().unwrap();
        fs::write(root.path().join("input"), "private-sentinel").unwrap();
        let mut child = Command::new(env!("CARGO_BIN_EXE_juggler"))
            .arg("serve")
            .args(options)
            .current_dir(root.path())
            .env("XDG_STATE_HOME", root.path().join("state"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let reader = BufReader::new(child.stdout.take().unwrap());
        let (sender, lines) = mpsc::channel();
        thread::spawn(move || {
            for line in reader.lines() {
                if sender.send(line.unwrap()).is_err() {
                    break;
                }
            }
        });
        let mut client = Self {
            child,
            lines,
            _root: root,
            seq: 0,
        };
        let init=client.call("initialize",json!({
            "protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"smoke","version":"1"}
        }));
        assert_eq!(init["result"]["serverInfo"]["name"], "juggler");
        client.send(json!({"jsonrpc":"2.0","method":"notifications/initialized"}));
        client
    }

    fn send(&mut self, data: Value) {
        writeln!(self.child.stdin.as_mut().unwrap(), "{data}").unwrap();
    }

    fn call(&mut self, method: &str, params: Value) -> Value {
        self.seq += 1;
        self.send(json!({"jsonrpc":"2.0","id":self.seq,"method":method,"params":params}));
        let line = self.lines.recv_timeout(Duration::from_secs(8)).unwrap();
        assert!(!line.contains("private-sentinel"));
        let response: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(response["id"], self.seq, "{response}");
        response
    }

    fn tool(&mut self, name: &str, args: Value) -> Value {
        self.call("tools/call", json!({"name":name,"arguments":args}))
    }

    fn data(&mut self, name: &str, args: Value) -> Value {
        let reply = self.tool(name, args);
        assert!(
            reply["error"].is_null() && reply["result"]["isError"] != true,
            "{reply}"
        );
        serde_json::from_str(reply["result"]["content"][0]["text"].as_str().unwrap()).unwrap()
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[test]
fn readonly_is_advertised_and_enforced() {
    let mut c = Client::new(&["--read-only", "--allow", "input"]);
    let list = c.call("tools/list", json!({}));
    let tools = list["result"]["tools"].as_array().unwrap();
    assert_eq!(tools.len(), 5);
    for t in tools {
        assert_eq!(t["annotations"]["readOnlyHint"], true);
        assert!(
            ["snapshot", "explain", "recall", "wait", "delta"]
                .contains(&t["name"].as_str().unwrap())
        );
    }
    let result = c.tool("record", json!({"name":"note","text":"hidden"}));
    assert!(result["error"].is_object() || result["result"]["isError"] == true);
    assert_eq!(c.data("snapshot", json!({}))["items"], json!([]));
}

#[test]
fn authorized_watch_snapshot_and_delta_round_trip() {
    let mut c = Client::new(&["--allow", "input"]);
    let wrong = c.tool("watch", json!({"name":"w","path":"other"}));
    assert_eq!(wrong["result"]["isError"], true, "{wrong}");
    c.data("watch", json!({"name":"w","path":"input"}));
    let before = c.data("snapshot", json!({}));
    c.data(
        "record",
        json!({"name":"check","text":"done","on":["w"],"since":before["cursor"]}),
    );
    let delta = c.data("delta", json!({"since":before["cursor"]}));
    assert_eq!(delta["changes"][0]["text"], "done");
    fs::write(c._root.path().join("input"), "new").unwrap();
    let after = c.data("wait", json!({"since":delta["cursor"], "timeout":0}));
    assert_eq!(after["changes"][1]["status"], "stale");
    assert_eq!(after["timed_out"], false);
}

#[test]
fn default_server_does_not_offer_file_or_command_access() {
    let mut c = Client::new(&[]);
    let v = c.call("tools/list", json!({}));
    for tool in v["result"]["tools"].as_array().unwrap() {
        assert!(!["run", "watch", "codex", "forget"].contains(&tool["name"].as_str().unwrap()));
    }
    c.data("focus", json!({"name":"example"}));
    c.data("pin", json!({"name":"goal","text":"keep"}));
    assert_eq!(
        c.data("snapshot", json!({"budget":0}))["items"][0]["text"],
        "keep"
    );
}
