#!/usr/bin/env bash
# Fetch the pinned cargo-about, then generate the Rust notices.
# stdout of the fetch must be only the install directory. A checksum
# "OK" line on stdout makes generate-rust-notices.sh put garbage on PATH.
#
# Usage: test-cargo-about.sh [output-file]
# With no path, the generated file is left in a temp dir and removed.
set -euo pipefail

DIST="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
fail() { echo "FAIL: $*" >&2; exit 1; }
pass() { echo "PASS: $*"; }

out_file="${1:-}"
fetch_only=0
if [[ "$out_file" == "--fetch-only" ]]; then
    fetch_only=1
    out_file=""
fi
TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT
DEST="$TMP/cargo-about"

captured="$(CARGO_ABOUT_DEST="$DEST" bash "$DIST/fetch-cargo-about.sh")"
lines="$(printf '%s\n' "$captured" | wc -l | tr -d ' ')"
[[ "$lines" == "1" ]] || fail "fetch stdout is ${lines} lines, want 1: ${captured}"
[[ "$captured" == "$DEST" ]] || fail "fetch stdout is not the install dir: ${captured}"
[[ -x "$captured/cargo-about" ]] || fail "cargo-about binary missing at ${captured}"
# Same capture generate-rust-notices.sh uses, including a warm cache.
bin_dir="$(CARGO_ABOUT_DEST="$DEST" bash "$DIST/fetch-cargo-about.sh")"
[[ "$bin_dir" == "$DEST" ]] || fail "cached fetch stdout is not the install dir: ${bin_dir}"
if ! PATH="${bin_dir}:${PATH}" command -v cargo-about >/dev/null; then
    fail "cargo-about is not on PATH after fetch"
fi
ver="$(PATH="${bin_dir}:${PATH}" cargo-about --version)"
printf '%s\n' "$ver" | grep -q '0.9.3' || fail "cargo-about version is not 0.9.3: ${ver}"
pass "fetch stdout is only the cargo-about directory"
if [[ "$fetch_only" -eq 1 ]]; then
    exit 0
fi

if [[ -z "$out_file" ]]; then
    out_file="$TMP/THIRD-PARTY-LICENSES"
fi
mkdir -p "$(dirname "$out_file")"
CARGO_ABOUT_DEST="$DEST" bash "$DIST/generate-rust-notices.sh" "$out_file"
grep -q 'Business Source License 1.1' "$out_file" || fail "generated notices missing the Business Source License"
grep -q 'surrealdb 3.2.3' "$out_file" || fail "generated notices missing surrealdb 3.2.3"
grep -q 'Mozilla Public License' "$out_file" || fail "generated notices missing the Mozilla Public License"
pass "fetch then generate wrote Rust notices"
