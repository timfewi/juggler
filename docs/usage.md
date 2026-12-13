# Working with Juggler

## Choose the scope

The canonical project root and session name identify an independent store.
The root defaults to the current directory and the session to `default`.
Place both flags before the command.

```sh
juggler --root . --session alice focus migration
juggler --root . --session alice pin goal "Keep the old data format readable"
juggler --root . --session alice record next "Verify the rollback fixture"
juggler --root . --session alice snapshot --budget 800
```

Focus starts as `main`. Switching focus persists across processes using the
same store. Jobs finish in the focus where they started. Use separate sessions
for independent agents. Use the same session and root for collaborators.
A focus is an organizational unit, not an access boundary.

Names use 1–64 ASCII letters, digits, dots, underscores or hyphens. Notes
accept up to 2,048 UTF-8 bytes. Each focus supports 128 items including up to
24 watches. Use `archive NAME` and `restore NAME` for ordinary notes and
finished jobs. `recall NAME` includes archived items. Stale note text stays
hidden. `forget NAME` drops an item but leaves event metadata. Remove
dependents before forgetting a watch.

## Follow a background check

The shell owns the background process. Use a disposable log outside the
source tree and a project with a Cargo lockfile. This example uses jq.

```sh
juggler tree code src
juggler watch deps Cargo.lock
juggler watch output build.log --progress
cursor=$(juggler snapshot | jq -r .cursor)
juggler run build --on code --on deps -- cargo build --locked >build.log 2>&1 &
pid=$!
# Ignore intermediate log updates and earlier builds.
juggler wait "$cursor" --job build --next --timeout 60
wait "$pid"
```

With `--next`, wait for a job started after the supplied cursor, even when
it has not registered yet. Keep that original cursor when retrying a timed-out
`--next` wait. Without this option, a named job must already exist and a
finished job returns immediately. Check `timed_out` and the job status.
A timeout leaves the command running. `run` forwards streams unchanged and
returns the child's exit code, including nonzero exits. A terminated wrapper
is reported as interrupted on the next observation. Its child may still run.

A plain `wait CURSOR` wakes on any observed change. It defaults to 30 seconds
and accepts 0–300. `delta CURSOR` returns immediately. Both return the latest
state for each changed name in revision order. A deleted name appears as
`forgotten`. A hidden item appears as `dormant`. Each consumer keeps its own
cursor. Take a new snapshot when changing focus or after a cursor expires.
Use the cursor from a snapshot, delta or wait. Using a write receipt as a
checkpoint may skip concurrent changes.

## Attach evidence to a note

```sh
juggler watch lock Cargo.lock
cursor=$(juggler snapshot | jq -r .cursor)
# Inspect the lockfile here, then record only what you established.
juggler record review "Lockfile reviewed" --on lock --since "$cursor"
```

The write fails if a named dependency was observed to change after the
cursor. Without `--since` the note refers to the current observation.
Recorded notes are user or agent assertions. Use `run` for an observed
process exit. Repeat `--on` to include multiple watches. Progress watches
are for activity only and cannot support evidence.

## Connect an MCP client

Start a local stdio server from the desired project, or configure the
client with an explicit root. For example, a Codex TOML entry could be

```toml
[mcp_servers.juggler]
command = "juggler"
args = ["--root", "/absolute/project/path", "--session", "review", "serve", "--read-only"]
```

| Mode                       | Tools exposed                                       |
| -------------------------- | --------------------------------------------------- |
| `serve --read-only`        | `snapshot`, `delta`, `wait`, `explain`, `recall`    |
| `serve`                    | Also `focus`, `record`, `pin`, `archive`, `restore` |
| `serve --allow Cargo.lock` | Also `watch` for the exact permitted file           |

Repeat `--allow` for more paths. The flag only controls new registrations.
Reads refresh existing watches. Recursive registration, process execution,
deletion and launching agents are CLI-only. Read-only servers still maintain
their own observation cache. Use a dedicated session with trusted clients.

A typical client requests `snapshot` with `{"budget":2048}`, keeps its cursor,
and calls `wait` with `{"since":"<cursor>","job":"build","timeout":30}`.
For any change, omit `job`. Parse the JSON in the text content block.
Handle MCP errors and use a client timeout longer than the wait.

## Send a brief

`juggler brief` removes healthy watches and per-item revisions from a ranked
snapshot. The omission count refers to budget exclusions. Supply the brief
as input to a harness at task boundaries. Juggler cannot evict text already
sent to a model.

`juggler codex` reads a task argument or stdin. It starts `codex exec` in
the selected root and writes the task plus a fresh brief to stdin. Options
after `--` go to the installed CLI. With `--live`, Juggler adds a cursor,
wait guidance and a process-local server called `juggler_local`. Reserve that
server name for this adapter. Your client's existing permissions still apply.

```sh
echo 'Summarize pending verification.' | juggler codex --agent co -- --sandbox read-only
```
