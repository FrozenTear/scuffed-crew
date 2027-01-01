#!/usr/bin/env bash
# The PKGBUILD copies in this repo list the checksums of the files next to
# them. makepkg refuses to build when one is wrong.
set -euo pipefail

DIST="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"

fail() { echo "FAIL: $*" >&2; exit 1; }
pass() { echo "PASS: $*" >&2; }

for pkgbuild in "$DIST"/aur/*/PKGBUILD; do
    dir="$(dirname "$pkgbuild")"
    name="$(basename "$dir")"
    # A PKGBUILD is bash. Read its two lists in a shell of its own.
    # shellcheck disable=SC2016 # expanded by the inner bash
    list="$(bash -c '
        source "$1"
        [[ ${#source[@]} -eq ${#sha256sums[@]} ]] || { echo "source and sha256sums differ in length" >&2; exit 1; }
        for i in "${!source[@]}"; do printf "%s %s\n" "${sha256sums[i]}" "${source[i]}"; done
    ' _ "$pkgbuild")" || fail "$name: could not read the sources"
    checked=0
    while read -r want file; do
        [[ "$file" == *://* ]] && continue
        [[ -f "$dir/$file" ]] || fail "$name: $file is not next to the PKGBUILD"
        got="$(sha256sum "$dir/$file")"
        got="${got%% *}"
        [[ "$got" == "$want" ]] || fail "$name: $file is $got, the PKGBUILD lists $want"
        checked=$((checked + 1))
    done <<<"$list"
    [[ "$checked" -gt 0 ]] || fail "$name: no local file was checked"
    pass "$name: checksums match the $checked local file(s)"
done
