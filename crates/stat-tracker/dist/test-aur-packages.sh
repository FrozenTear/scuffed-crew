#!/usr/bin/env bash
# The PKGBUILD copies in this repo list the checksums of the files next to
# them. makepkg refuses to build when one is wrong. The seed script next to
# them never overwrites a model it backed up before.
set -euo pipefail

DIST="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"

fail() { echo "FAIL: $*" >&2; exit 1; }
pass() { echo "PASS: $*" >&2; }

TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT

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

MODEL=koverwatch.traineddata
for seed in "$DIST"/aur/*/scuffed-stat-tracker-seed-tessdata; do
    name="$(basename "$(dirname "$seed")")"
    src="$TMP/$name/src"
    models="$TMP/$name/data/scuffed-stat-tracker/tessdata"
    mkdir -p "$src"
    run_seed() { HOME="$TMP/$name" SEED_SRC="$src" XDG_DATA_HOME="$TMP/$name/data" bash "$seed"; }
    echo 'release 1' > "$src/$MODEL"
    run_seed || fail "$name: the seed script failed"
    for own in 'self trained' 'another one' 'self trained'; do
        echo "$own" > "$models/$MODEL"
        run_seed || fail "$name: the seed script failed"
        cmp -s "$src/$MODEL" "$models/$MODEL" || fail "$name: the release's model is not in place"
    done
    grep -qx 'self trained' "$models/$MODEL.bak" || fail "$name: the first backup was overwritten"
    grep -qx 'another one' "$models/$MODEL.bak.1" || fail "$name: the second backup is missing"
    [[ ! -e "$models/$MODEL.bak.2" ]] || fail "$name: a model that has a backup was backed up again"
    pass "$name: the seed script keeps each replaced model"
done
