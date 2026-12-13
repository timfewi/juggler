# Contributing to Juggler

Enter the pinned Linux toolchain with `devenv shell` or `nix develop`.
Both use the packages declared in [devenv.nix](devenv.nix). Run `just hooks`
once per clone to enable the pre-commit check. Commit from the development
shell so the hook can find `project-check` on PATH.

- `just fmt` applies formatting. Use `just fmt-check` to preview differences.
- `just start --help` runs the CLI. Use `just build` for a release binary.
- `just test` runs the CLI and MCP tests. `just demo` runs an isolated handoff.
- `just check` checks formatting, Nix and Rust code, runs the tests and
  demo, and validates the recorded benchmark results.
- `just verify` adds `just package` to evaluate the flake and build the package.

See the [check manifest](.project-checks.json) for the full list and
[CI](.github/workflows/ci.yml) for Cargo commands. Keep Cargo.lock in sync.

For a new behavior, add a CLI integration test using a temporary project and
an isolated state directory. Cover both successful and rejected operations.
Exercise MCP changes over stdio in `tests/mcp.rs`. Keep tests offline once
dependencies are available. The [live agent experiments](benchmarks/README.md)
are optional and metered.

Keep fixtures synthetic. Do not include real sessions, logs, home paths,
credentials or checkouts in issues and pull requests. Document any change
to persisted state, context ranking or the MCP surface. Include what you
tested and any limitations in the pull request.
