#!/bin/sh
# Checks formatting, then lints the portable code and the Windows code.
set -eu
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo clippy --target x86_64-pc-windows-gnu -- -D warnings
