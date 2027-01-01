#!/bin/sh
# Builds site/stream.wasm. Needs: rustup target add wasm32-unknown-unknown
set -e
cd "$(dirname "$0")"
cargo build --release --target wasm32-unknown-unknown
cp target/wasm32-unknown-unknown/release/rustream_site.wasm ../site/stream.wasm
