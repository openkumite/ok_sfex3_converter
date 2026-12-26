#!/bin/sh
# Every check of this project.
set -e
cd "$(dirname "$0")"
cargo fmt --all -- --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
