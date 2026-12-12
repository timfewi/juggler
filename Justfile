default:
    @just --list

# Format, lint, exercise the CLI and MCP, and check the recorded benchmark
check:
    cargo fmt --all --check
    cargo clippy --locked --all-targets -- -D warnings
    cargo test --locked
    cargo build --locked
    bash examples/handoff.sh target/debug/juggler
    python3 benchmarks/report.py benchmarks/results/astra.jsonl

# Build an optimized executable
build:
    cargo build --release --locked

# Verify the Nix package
package:
    nix flake check
    nix build --no-link --print-out-paths
