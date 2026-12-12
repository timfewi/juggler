"""Summarize paired agent runs without charging cached tokens twice."""
from collections import Counter
import json
from pathlib import Path
import sys

from astra import CASES


def summarize(rows):
    for mode in ("baseline", "juggler"):
        batch = [r for r in rows if r["mode"] == mode]
        usage = Counter()
        for row in batch:
            usage.update(row["usage"])
        print(json.dumps({
            "mode": mode,
            "runs": len(batch),
            "correct": sum(r["correct"] for r in batch),
            "calls": sum(r["calls"] for r in batch),
            "input": usage["input_tokens"],
            "uncached": usage["input_tokens"] - usage["cached_input_tokens"],
            "output": usage["output_tokens"],
            "agent_seconds": round(sum(r["seconds"] for r in batch), 2),
            "setup_ms": round(sum(r["setup_ms"] for r in batch), 1),
        }))


if __name__ == "__main__":
    data = [json.loads(line) for line in Path(sys.argv[1]).read_text().splitlines()]
    pairs = Counter((r["case"], r["mode"]) for r in data)
    if not pairs or any(r["mode"] not in ("baseline", "juggler") or
                        pairs[r["case"], "baseline"] != pairs[r["case"], "juggler"]
                        for r in data):
        raise SystemExit("expected matched pairs of baseline and Juggler runs")
    for row in data:
        statuses = CASES[row["case"]]
        expected = {**statuses, "release": all(s == "passed" for s in statuses.values())}
        if (row["answer"] == expected) != row["correct"]:
            raise SystemExit("incorrectly scored response")
    summarize(data)
