<p align="center">
  <img src="assets/juggler.svg" width="124" height="124" alt="Juggler logo">
</p>
<h1 align="center">Juggler</h1>
<p align="center"><strong>Give coding agents the right context at the right time.</strong></p>
<p align="center">
  <a href="https://github.com/timfewi/juggler/actions/workflows/ci.yml"><img src="https://github.com/timfewi/juggler/actions/workflows/ci.yml/badge.svg" alt="CI"></a>
  <a href="LICENSE">Apache-2.0</a> · Linux · Rust · SQLite · MCP
</p>

Your tests passed. Then someone changed a file. The next agent sees **stale**
and the input that changed, even if the last exit code was zero.

Juggler runs checks, remembers their inputs and builds a short handoff for
Codex or another MCP client. It can wait through noisy build logs and return
the final job status in one tool call. All tracking runs locally, on demand.

## Try it from this checkout

```sh
devenv shell -- just demo
devenv shell -- just start --help
```

The demo runs a check in a temporary project, changes an input and prints
both briefs. Look for `passed` followed by `stale`. It needs no agent or API key.

Enter `devenv shell` or `nix develop` for development. Run `just hooks` once
per clone, `just check` for the local checks and `just verify` to include the
Nix build. See [Contributing](CONTRIBUTING.md) for individual commands.

## Install

On Linux with a recent stable Rust toolchain and a C compiler, run

```sh
cargo install --locked --git https://github.com/timfewi/juggler.git
```

With Nix, try `nix run github:timfewi/juggler -- --help` or install with
`nix profile add github:timfewi/juggler`. File watches require Linux 5.6+
with `openat2` available.

## See a check go stale

Run this in a scratch directory with Juggler on your PATH.

```sh
mkdir src
echo 'version=21' > src/release.conf

juggler focus release
juggler tree source src
juggler run preflight --on source -- grep -qx version=21 src/release.conf
juggler brief

echo 'version=22' > src/release.conf
juggler brief
```

The second brief contains this item.

```json
{
  "exit": 0,
  "invalidated_by": "source",
  "name": "preflight",
  "on": ["source"],
  "status": "stale"
}
```

Run the check again to replace that result. A file reverting to its old
contents cannot clear an observed invalidation. Try the
[self-contained demo](examples/handoff.sh) for an isolated run.

## Use it with Codex

From a Rust checkout, name the inputs once and wrap the usual test command.

```sh
juggler tree implementation src
juggler tree integration tests
juggler watch manifest Cargo.toml
juggler watch lock Cargo.lock
juggler run tests --on implementation --on integration --on manifest --on lock -- cargo test --locked
juggler codex "Which checks are still current?" -- --sandbox read-only
```

Choose watches that cover your project's inputs. Omit the `integration` watch
and its `--on` flag if there is no `tests` directory.
The brief travels with the task. For a CLI installed as `co`, use
`--agent co`. Add `--live` for a read-only MCP connection during this call.

```sh
juggler codex --agent co --live "Wait for tests if running. Summarize the result." \
  -- --model gpt-6.3-astra --sandbox read-only
```

This invokes your agent and may incur usage charges. Preview the data with
`juggler brief`. Live mode also exposes the current focus through MCP. No
persistent Codex settings are edited. See the [integration guide](docs/usage.md)
for background jobs, sessions, cursor handling and other clients.

## Measured with a local Codex CLI

In a [paired synthetic benchmark](benchmarks/README.md), GPT-6.3-Astra made
the same six correct release decisions in each condition. Supplying the
brief eliminated six agent tool calls across those tasks.

| Six runs per condition            | Plain prompt | With brief |
| --------------------------------- | -----------: | ---------: |
| Correct decisions                 |          6/6 |        6/6 |
| Agent tool calls                  |            6 |          0 |
| Input tokens including cache hits |      159,955 |     78,684 |
| Input tokens excluding cache hits |       35,539 |     21,852 |
| Setup and checks, total           |        99 ms |     335 ms |

These were small handoffs with known inputs. Cache state, task complexity
and the cost of registering dependencies can change the outcome.

## Operating limits

- Juggler observes configured inputs on access and while waiting. Changes
  between observations can go unnoticed. A check covers only what you track.
- Snapshots rank pinned notes and warnings first. The default 4,096-byte
  budget is soft. `juggler explain` shows what was omitted.
- File contents and subprocess output stay out of the database. Notes are
  stored as written. Keep secrets out of names, notes and prompts.
- A local result is evidence for an agent. Keep your release checks in place.

[Usage](docs/usage.md) · [Design](docs/design.md) · [Security](SECURITY.md) ·
[Contributing](CONTRIBUTING.md) · [Apache License 2.0](LICENSE) · Copyright 2026 timfewi
