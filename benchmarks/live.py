"""Opt-in live MCP smoke test with a real, metered Codex CLI session."""
import argparse
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import threading
import time


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, default=Path("target/release/juggler"))
    parser.add_argument("--agent", default="co")
    args = parser.parse_args()
    binary = args.binary.resolve()
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp, "workspace")
        root.mkdir()
        state = Path(tmp, "state")
        opts = {"cwd": root, "env": {**os.environ, "XDG_STATE_HOME": str(state)}, "text": True}
        command = [binary, "--session", "live"]

        def cli(*args):
            output = subprocess.check_output([*command, *args], **opts)
            return json.loads(output)

        log = root / "build.log"
        log.touch()
        cli("watch", "progress", log.name, "--progress")
        job = subprocess.Popen(
            [*command, "run", "build", "--", sys.executable, "-c",
             "import sys; sys.stdin.read(); sys.exit(23)"],
            stdin=subprocess.PIPE, **opts,
        )
        try:
            for _ in range(100):
                if any(i["status"] == "running" for i in cli("snapshot")["items"]):
                    break
                time.sleep(0.05)
            else:
                raise RuntimeError("job never started")
            task = """Use only the juggler_local MCP wait tool to wait for build to
finish. Pass job=build, timeout=30, and the supplied cursor as since. Ignore
unrelated log activity. Reply with the numeric exit code alone."""
            agent = subprocess.Popen(
                [*command, "codex", "--live", "--agent", args.agent, task, "--",
                 "--ephemeral", "--ignore-user-config", "--skip-git-repo-check",
                 "--sandbox", "read-only", "--model", "gpt-6.3-astra",
                 "-c", 'model_reasoning_effort="medium"', "--json"],
                stdout=subprocess.PIPE, **opts,
            )
            timer = threading.Timer(120, agent.kill)
            timer.start()
            calls = []
            answer = None
            try:
                for line in agent.stdout:
                    event = json.loads(line)
                    item = event.get("item", {})
                    if event["type"] == "item.started" and item.get("tool") == "wait":
                        for i in range(3):
                            log.write_text(f"private progress {i}\n" * (i + 1))
                            time.sleep(0.4)
                        job.stdin.close()
                    if event["type"] != "item.completed":
                        continue
                    if item["type"] == "mcp_tool_call":
                        calls.append((item["server"], item["tool"], item["status"]))
                        if "private progress" in json.dumps(item):
                            raise RuntimeError("log contents leaked")
                    elif item["type"] == "command_execution":
                        calls.append("shell")
                    elif item["type"] == "agent_message":
                        answer = item["text"].strip()
                if agent.wait() or answer != "23" or calls != [("juggler_local", "wait", "completed")]:
                    raise RuntimeError(f"unexpected result: {calls}, answer={answer!r}")
                print(json.dumps({"calls": calls, "observed_exit": int(answer)}))
            finally:
                timer.cancel()
                if agent.poll() is None:
                    agent.kill()
                    agent.wait()
        finally:
            job.stdin.close()
            job.wait(timeout=10)


if __name__ == "__main__":
    main()
