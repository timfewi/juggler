set shell := ["bash", ".just-shell"]
set positional-arguments

# Show available recipes.
default:
    @just --list

# Open the local project guide in a browser.
tabula-view:
    @tabula view . --open

# Install the pre-commit hook in a fresh clone.
hooks:
    @python3 .husky-setup.py

# Format supported files with the pinned tools.
fmt:
    @python3 .project-format.py write rust

# Check formatting without changing files.
fmt-check:
    @python3 .project-format.py check rust

# Run formatters, linters, tests, the handoff demo and the recorded benchmark report.
check *args:
    @project-check fast "$@"

alias lint := check

# Include flake evaluation and the Nix package build.
verify *args:
    @project-check full "$@"

# Run the CLI from this checkout.
start *args:
    @cargo run --locked -- "$@"

# Run the CLI and MCP integration tests.
test *args:
    @cargo test --locked "$@"

# Show a passing check becoming stale in an isolated project.
demo:
    @cargo build --locked
    @bash examples/handoff.sh "${CARGO_TARGET_DIR:-target}/debug/juggler"

# Build an optimized executable.
build *args:
    @cargo build --release --locked "$@"

# Verify the Nix package.
package:
    nix flake check --no-write-lock-file --all-systems --option warn-dirty false
    nix build --no-write-lock-file --no-link --print-out-paths --option warn-dirty false
