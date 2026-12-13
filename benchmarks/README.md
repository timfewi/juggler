# Does a brief help Astra?

This experiment measures the cost of handing off a release decision after
four checks ran. Each case uses a fresh directory, four small config files
and four JSON records with input paths, SHA-256 digests and exit codes.
Both conditions have access to the same files and receive the same task.

- **Baseline.** Run each grep check directly and give the agent the task.
- **Brief.** Register each input, run the same check through Juggler and
  append the output of `juggler brief` to the task. This adds local work.
  No model is involved in generating the brief.

The agent must classify each check and decide whether to release. One case
changes a host input after a passing check. Another combines a stale API
result with a failing UI check. The third leaves all inputs current and
passing. The prompt tells both arms how to use tracker evidence if supplied.
Each case runs twice, reversing the order on the second pass.

## Recorded run

[Raw scores and counters](results/astra.jsonl) from a local `co` launcher
running Codex CLI 0.177.1 with `--model gpt-6.3-astra`, medium reasoning,
read-only sandbox and ephemeral sessions. The model identifier is the
requested CLI setting. These counters do not attest the backend model.

| Total over six runs each                     | Plain prompt | With brief |
| -------------------------------------------- | -----------: | ---------: |
| Correct classifications and release decision |          6/6 |        6/6 |
| Completed agent shell or MCP calls           |            6 |          0 |
| Reported input tokens                        |      159,955 |     78,684 |
| Input minus cached input                     |       35,539 |     21,852 |
| Output tokens                                |          595 |        160 |
| Local setup including checks                 |      99.1 ms |   335.1 ms |
| CLI wall time including startup              |      69.20 s |    44.42 s |

The baseline already batched the inspection into a single call per task.
The brief removed that call. Input including cache hits fell by about 51%,
uncached input by 39%. Cache warmth and fixed instructions influence these
numbers. There is no price estimate here. The benchmark measures small,
preconfigured handoffs, excludes the human effort to identify dependencies
and cannot predict gains on a full deployment. It found no accuracy gain.

## Reproduce

Summarize the saved results offline with Python 3.

```sh
python3 benchmarks/report.py benchmarks/results/astra.jsonl
```

The following commands **use a signed-in client and can incur charges**.
They run 12 real agent sessions for the comparison and one for the live test.
Replace `co` with `codex` if needed. The scripts use synthetic projects,
request read-only execution and do not write user configuration. Local
system policies and hooks can still apply.

```sh
cargo build --release --locked
python3 benchmarks/astra.py --agent co --repeat 2 > /tmp/juggler-runs.jsonl
python3 benchmarks/report.py /tmp/juggler-runs.jsonl
python3 benchmarks/live.py --agent co
```

[The live test](live.py) exercises the actual `juggler codex --live`
adapter. The job blocks until the agent starts a wait call. The test
changes the log three times, then releases the job with exit 23. Success
requires one completed Juggler wait, the right exit code and no log body in
that tool result. This checks integration and behavior separately from the
token comparison. CI runs only local tests and the offline score summary.
