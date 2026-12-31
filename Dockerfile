# Rust and MinGW for cross-compiling zx.exe from Linux, and NSIS for its installer. Nothing is installed on the host.
FROM rust:1.101.0-slim-trixie

RUN apt-get update \
    && apt-get install -y --no-install-recommends gcc-mingw-w64-x86-64 nsis \
    && rm -rf /var/lib/apt/lists/* \
    && rustup target add x86_64-pc-windows-gnu \
    && rustup component add clippy rustfmt

ENV CARGO_TARGET_DIR=/target
WORKDIR /src
