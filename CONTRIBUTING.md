# Contributing to Juggler

For a repeatable Linux environment run `nix develop`, then `just check`.
This runs formatting, Clippy, tests, a local handoff and a check of the
recorded benchmark. `just package` evaluates the flake and builds the
package. With Cargo alone, use the commands in
[CI](.github/workflows/ci.yml). Keep Cargo.lock in sync.

For a new behavior, add a CLI integration test using a temporary project and
an isolated state directory. Cover both successful and rejected operations.
Exercise MCP changes over stdio in `tests/mcp.rs`. Keep tests offline once
dependencies are available. The [live agent experiments](benchmarks/README.md)
are optional and metered.

Keep fixtures synthetic. Do not include real sessions, logs, home paths,
credentials or checkouts in issues and pull requests. Document any change
to persisted state, context ranking or the MCP surface. Include what you
tested and any limitations in the pull request.
