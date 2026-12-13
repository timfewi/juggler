# Juggler

Juggler tracks local checks and notes for coding agents. A successful exit
records what happened. When a watched input changes, the next observation
marks dependent results stale. The [demo](../examples/handoff.sh) exercises
this transition in a disposable project.

## State and observations

The [CLI](../src/main.rs) runs commands and waits for changes. The
[store](../src/store.rs) selects a SQLite database per project root and
session, then refreshes the current focus in a transaction. The
[file reader](../src/files.rs) observes files, trees and log progress on
demand. The [board](../src/board.rs) tracks dependencies, invalidates
results and ranks items for snapshots. A watch covers only its declared
inputs. See the [design](../docs/design.md) for limits.

## Agent interfaces

The [Codex adapter](../src/codex.rs) sends a compact brief to the client.
The [stdio MCP server](../src/mcp.rs) shares the same state and supports a
read-only mode. Only the CLI can run a job. The [usage guide](../docs/usage.md)
covers sessions, cursors and background checks.

## Development

The [flake](../flake.nix) builds the package and uses the tool list in
[devenv.nix](../devenv.nix). The [Just recipes](../Justfile) and
[check manifest](../.project-checks.json) run the [CLI](../tests/cli.rs)
and [MCP](../tests/mcp.rs) integration tests. See [Contributing](../CONTRIBUTING.md)
for the workflow.
