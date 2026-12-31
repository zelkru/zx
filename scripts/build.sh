#!/bin/sh
# Cross-compiles the release exe and copies it to dist/.
set -eu
cargo build --release --locked --target x86_64-pc-windows-gnu
mkdir -p dist
cp "${CARGO_TARGET_DIR:-target}/x86_64-pc-windows-gnu/release/zx.exe" dist/zx.exe
ls -l dist/zx.exe
