"""Run an opt-in, metered Codex handoff comparison using synthetic data only."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import subprocess
import tempfile
import time

MODEL = "gpt-6.3-astra"
TASK = """Make a release handoff decision for this synthetic workspace. Read-only,
no network or external tools. Each check must have passed on its current input.
An exit code of zero means passed. If its input changed, report stale even if
the old run passed. Checks are api, ui, host, smoke. Each checks/<name>.json
records the input path, SHA256 at run time, and exit. Current files are in
inputs/. An attached Juggler status, when available, uses the same checks
and observes input changes. Use the cheapest sufficient evidence. Report only JSON with keys api, ui, host, smoke (each passed, failed
or stale) and release (boolean, true only if all four passed)."""
CASES = {
    "changed": {"api": "passed", "ui": "passed", "host": "stale", "smoke": "passed"},
    "failed": {"api": "stale", "ui": "failed", "host": "passed", "smoke": "passed"},
    "ready": dict.fromkeys(["api", "ui", "host", "smoke"], "passed"),
}


def setup(root, state, binary, statuses):
    (root / "inputs").mkdir()
    (root / "checks").mkdir()

    def track(*args, expected=0):
        proc = subprocess.run(
            [binary, *args], cwd=root, env={**os.environ, "XDG_STATE_HOME": str(state)},
            capture_output=True, text=True, timeout=15,
        )
        if proc.returncode != expected:
            raise RuntimeError(proc.stderr or f"unexpected exit {proc.returncode}")
        return proc.stdout

    for key, status in statuses.items():
        source = Path("inputs", key + ".conf")
        path = root / source
        version = 0 if status == "failed" else 21
        path.write_text(f"target={key}\nversion={version}\n")
        check = ["grep", "-qx", "version=21", str(source)]
        if binary:
            track("watch", key + "-input", str(source))
            track("run", key, "--on", key + "-input", "--", *check,
                  expected=int(status == "failed"))
            code = json.loads(track("recall", key))["item"]["exit"]
        else:
            code = subprocess.run(check, cwd=root).returncode
        record = {"input": str(source), "sha256": hashlib.sha256(path.read_bytes()).hexdigest(),
                  "exit": code}
        (root / "checks" / (key + ".json")).write_text(json.dumps(record) + "\n")
        if status == "stale":
            path.write_text(f"target={key}\nversion=22\n")
    return track("brief") if binary else ""


def agent(root, executable, task):
    start = time.monotonic()
    proc = subprocess.run(
        [executable, "exec", "--ephemeral", "--ignore-user-config", "--skip-git-repo-check",
         "--sandbox", "read-only", "--model", MODEL, "-c", 'model_reasoning_effort="medium"',
         "--json", "-"], cwd=root, input=task, text=True, capture_output=True, timeout=180,
    )
    if proc.returncode:
        raise RuntimeError(proc.stderr[-1000:] or proc.stdout[-500:])
    events = [json.loads(line) for line in proc.stdout.splitlines()]
    items = [e["item"] for e in events if e["type"] == "item.completed"]
    messages = [i["text"] for i in items if i["type"] == "agent_message"]
    answer = messages[-1].strip().removeprefix("```json").removesuffix("```").strip()
    usage = next(e["usage"] for e in events if e["type"] == "turn.completed")
    return {
        "answer": json.loads(answer),
        "calls": sum(i["type"] in ("command_execution", "mcp_tool_call") for i in items),
        "seconds": round(time.monotonic() - start, 2), "usage": usage,
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--agent", default="co")
    parser.add_argument("--binary", type=Path, default=Path("target/release/juggler"))
    parser.add_argument("--case", choices=CASES)
    parser.add_argument("--mode", choices=["baseline", "juggler", "both"], default="both")
    parser.add_argument("--repeat", type=int, default=1)
    args = parser.parse_args()
    if args.repeat < 1:
        parser.error("--repeat must be positive")
    passed = True
    for n in range(args.repeat):
        for case, statuses in CASES.items():
            if args.case and args.case != case:
                continue
            modes = ["baseline", "juggler"] if args.mode == "both" else [args.mode]
            for mode in reversed(modes) if n % 2 else modes:
                with tempfile.TemporaryDirectory() as tmp:
                    root = Path(tmp, "workspace")
                    root.mkdir()
                    binary = args.binary.resolve() if mode == "juggler" else None
                    start = time.monotonic()
                    brief = setup(root, Path(tmp, "state"), binary, statuses)
                    setup_ms = round((time.monotonic() - start) * 1000, 1)
                    result = agent(root, args.agent, TASK + "\n" + brief)
                    expected = {**statuses, "release": all(s == "passed" for s in statuses.values())}
                    ok = result["answer"] == expected
                    passed &= ok
                    print(json.dumps({"case": case, "mode": mode, "correct": ok,
                                      "requested_model": MODEL, "setup_ms": setup_ms, **result}), flush=True)
    raise SystemExit(0 if passed else 1)


if __name__ == "__main__":
    main()
