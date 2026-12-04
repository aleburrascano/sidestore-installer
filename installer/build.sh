#!/usr/bin/env bash
set -euo pipefail

rust_image=rust:1.100.0-bookworm
here=$(cd "$(dirname "$0")" && pwd)
cargo_home=${CARGO_HOME_CACHE:-${XDG_CACHE_HOME:-$HOME/.cache}/sidestore-installer-cargo}

(($# >= 1)) || { echo "usage: $0 <cargo arguments>   e.g. $0 test, $0 clippy -- -D warnings, $0 build --release" >&2; exit 2; }

mkdir -p "$cargo_home"
cargs=$(printf '%q ' "$@")

heavy=${HEAVY_SH:-/home/ubuntu/.claude/bin/heavy.sh}
[[ -x $heavy ]] || heavy=

$heavy docker run --rm \
  -v "$here":/src -v "$cargo_home":/usr/local/cargo/registry \
  -w /src "$rust_image" sh -c \
  "{ [ $1 != clippy ] || rustup component add clippy; } && cargo $cargs; rc=\$?; chown -R $(id -u):$(id -g) /src; exit \$rc"
