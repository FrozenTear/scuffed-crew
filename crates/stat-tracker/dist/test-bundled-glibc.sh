#!/usr/bin/env bash
# check-bundled-glibc.sh compares versions, and fails when it had nothing to look at.
set -euo pipefail

DIST="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
CHECK="$DIST/check-bundled-glibc.sh"

fail() { echo "FAIL: $*" >&2; exit 1; }
pass() { echo "PASS: $*" >&2; }

TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT

bash "$CHECK" --expect-ok 2.35 2.35
bash "$CHECK" --expect-ok 2.34 2.35
bash "$CHECK" --expect-ok 2.2.5 2.35
bash "$CHECK" --expect-fail 2.36 2.35
bash "$CHECK" --expect-fail 2.35.1 2.35
pass "glibc floor comparator"

# $1 is text the failure must contain; the rest are the arguments.
refuses() {
    local want="$1" out
    shift
    if out="$(bash "$CHECK" "$@" 2>&1)"; then
        fail "passed with: $*"
    fi
    [[ "$out" == *"$want"* ]] || fail "wanted '$want', got: $out"
}

mkdir -p "$TMP/libs" "$TMP/empty" "$TMP/text" "$TMP/dangling"
ELF="$(readlink -f "$(command -v env)")"
cp "$ELF" "$TMP/libs/tool"
printf 'notes\n' > "$TMP/libs/README"
printf 'notes\n' > "$TMP/text/README"
cp "$ELF" "$TMP/dangling/tool"
ln -s gone.so "$TMP/dangling/libgone.so"

bash "$CHECK" 99.0 "$TMP/libs/tool" "$TMP/libs" >/dev/null || fail "a good folder was refused"
refuses "is newer than 2.0" 2.0 "$TMP/libs"
pass "a real program is checked against the floor"

refuses "missing file" 99.0 "$TMP/libs" "$TMP/gone"
refuses "missing file" 99.0 "$TMP/dangling"
refuses "no ELF file" 99.0 "$TMP/libs" "$TMP/empty"
refuses "no ELF file" 99.0 "$TMP/text"
refuses "no ELF file" 99.0 "$TMP/libs/README"
pass "a missing file or a folder with nothing to check fails"

BASH_BIN="$(command -v bash)"
if out="$(PATH="$TMP/empty" "$BASH_BIN" "$CHECK" 99.0 "$TMP/libs" 2>&1)"; then
    fail "passed without readelf"
fi
[[ "$out" == *"readelf is not installed"* ]] || fail "missing readelf was not named: $out"
pass "a missing readelf fails"
