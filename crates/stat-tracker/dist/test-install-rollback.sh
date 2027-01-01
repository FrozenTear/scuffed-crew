#!/usr/bin/env bash
# An install that fails part way puts the programs and their libraries back,
# two installs do not run at the same time, and a reading model is never
# left half copied or lost.
set -euo pipefail
# Never reach the real user manager: install.sh and uninstall.sh call
# `systemctl --user` through SCUFFED_SYSTEMCTL.
export SCUFFED_SYSTEMCTL=/bin/true

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
DIST="$ROOT/dist"

fail() { echo "FAIL: $*" >&2; exit 1; }
pass() { echo "PASS: $*" >&2; }

TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT
TMP="$(cd -P "$TMP" && pwd)"

PKG="$TMP/pkg"
OCR_REL=lib/scuffed-stat-tracker/ocr
mkdir -p "$PKG/bin" "$PKG/assets" "$PKG/$OCR_REL" "$PKG/tessdata"
printf '%s\n' '#!/bin/sh' 'echo scuffed-stat-tracker 9' > "$PKG/bin/scuffed-stat-tracker"
printf '%s\n' '#!/bin/sh' 'echo stat-tracker-gui' > "$PKG/bin/stat-tracker-gui"
chmod +x "$PKG/bin/"*
printf 'new\n' > "$PKG/$OCR_REL/liblept.so.5"
printf 'new\n' > "$PKG/$OCR_REL/libtesseract.so.5"
cp "$ROOT/assets/"scuffed-stat-tracker{.desktop,.service,-session.service} "$PKG/assets/"
cp "$DIST/"{install.sh,uninstall.sh,install-paths.sh,systemd-unit.sh,import-session-env.sh} "$PKG/"

# $1 is HOME, the package is $INSTALL_PKG; more arguments are the environment.
run_install() {
    local home="$1" pkg="${INSTALL_PKG:-$PKG}"
    shift
    env -u XDG_CONFIG_HOME -u PREFIX HOME="$home" SKIP_INTEGRATION=1 "$@" \
        bash "$pkg/install.sh" 2> "$TMP/err"
}

# HOME with an older install.
old_home() {
    local p="$1/.local"
    mkdir -p "$p/bin" "$p/$OCR_REL"
    printf '%s\n' '#!/bin/sh' 'echo scuffed-stat-tracker 8' > "$p/bin/scuffed-stat-tracker"
    printf '%s\n' '#!/bin/sh' 'echo old gui' > "$p/bin/stat-tracker-gui"
    chmod +x "$p/bin/"*
    printf 'old\n' > "$p/$OCR_REL/liblept.so.5"
    printf 'old\n' > "$p/$OCR_REL/libtesseract.so.4"
}
# Every file under ~/.local with its checksum.
files_of() { (cd "$1/.local" && find . -type f -exec sha256sum {} + | sort -k 2); }

# ── a failed install ─────────────────────────────────────────────────────────

# Loads from the staged copy, not once it is installed.
BROKEN="$TMP/pkg-broken"
cp -a "$PKG" "$BROKEN"
cat > "$BROKEN/bin/stat-tracker-gui" <<'STUB'
#!/bin/sh
case "$0" in
    */.scuffed-stat-tracker-smoke/*) echo stat-tracker-gui ;;
    *) exit 1 ;;
esac
STUB

H="$TMP/home-broken"
old_home "$H"
before="$(files_of "$H")"
INSTALL_PKG="$BROKEN" run_install "$H" && fail "an app that cannot load was installed"
[[ "$(files_of "$H")" == "$before" ]] || fail "a failed load check changed the install: $(files_of "$H")"
pass "a program that cannot load puts programs and libraries back"

H="$TMP/home-first"
mkdir -p "$H"
INSTALL_PKG="$BROKEN" run_install "$H" && fail "an app that cannot load was installed"
[[ -z "$(files_of "$H")" ]] || fail "a failed first install left: $(files_of "$H")"
pass "a failed first install leaves nothing behind"

# A stand-in for mv that stops the install when the new app goes live.
mkdir -p "$TMP/shim-fail" "$TMP/shim-term"
REAL_MV="$(command -v mv)"
for how in fail term; do
    stop='echo "mv: no space left" >&2; exit 1'
    [[ "$how" == term ]] && stop='kill -TERM "$PPID"; exit 0'
    cat > "$TMP/shim-$how/mv" <<STUB
#!/bin/bash
for arg in "\$@"; do
    case "\$arg" in
        */.stat-tracker-gui.previous) ;;
        */.stat-tracker-gui.*) $stop ;;
    esac
done
exec "$REAL_MV" "\$@"
STUB
    chmod +x "$TMP/shim-$how/mv"
done

H="$TMP/home-full"
old_home "$H"
before="$(files_of "$H")"
run_install "$H" PATH="$TMP/shim-fail:$PATH" && fail "a failed copy was reported as installed"
[[ "$(files_of "$H")" == "$before" ]] || fail "a failed copy changed the install: $(files_of "$H")"
tail -n 1 "$TMP/err" | grep -q 'no space left' || fail "the reason is not the last line: $(cat "$TMP/err")"
pass "a copy that fails part way puts everything back"

H="$TMP/home-term"
old_home "$H"
before="$(files_of "$H")"
rc=0
run_install "$H" PATH="$TMP/shim-term:$PATH" || rc=$?
[[ "$rc" -eq 143 ]] || fail "TERM gave status $rc: $(cat "$TMP/err")"
[[ "$(files_of "$H")" == "$before" ]] || fail "TERM changed the install: $(files_of "$H")"
grep -q 'The install was cut off. The previous copies were put back.' "$TMP/err" \
    || fail "TERM was not explained: $(cat "$TMP/err")"
pass "an install that is cut off puts everything back"

# TERM while the files are being put back: right after each of these moves.
for held in previous .scuffed-stat-tracker.previous .stat-tracker-gui.previous; do
    mkdir -p "$TMP/shim-back"
    cat > "$TMP/shim-back/mv" <<STUB
#!/bin/bash
"$REAL_MV" "\$@" || exit
for arg in "\$@"; do
    [[ "\$arg" == */$held ]] && { echo "\$arg" >> "$TMP/terms"; kill -TERM "\$PPID"; }
done
exit 0
STUB
    chmod +x "$TMP/shim-back/mv"
    rm -f "$TMP/terms"
    H="$TMP/home-back-$held"
    old_home "$H"
    before="$(files_of "$H")"
    INSTALL_PKG="$BROKEN" run_install "$H" PATH="$TMP/shim-back:$PATH" \
        && fail "an app that cannot load was installed"
    [[ -s "$TMP/terms" ]] || fail "no signal was sent when $held was moved back"
    [[ "$(files_of "$H")" == "$before" ]] \
        || fail "TERM after $held was put back changed the install: $(files_of "$H")"
done
pass "a signal while the files are put back does not undo that"

H="$TMP/home-term"
run_install "$H" || fail "install failed: $(cat "$TMP/err")"
grep -qx new "$H/.local/$OCR_REL/liblept.so.5" || fail "the new library is not installed"
[[ ! -e "$H/.local/$OCR_REL/libtesseract.so.4" ]] || fail "the old Tesseract was left"
[[ -z "$(find "$H/.local" -name '.*' ! -path "$H/.local")" ]] || fail "install left hidden files"
pass "the next install goes through and leaves no held copies"

# ── two installs at the same time ────────────────────────────────────────────

if command -v flock >/dev/null 2>&1; then
    H="$TMP/home-lock"
    old_home "$H"
    before="$(files_of "$H")"
    # Holds the lock until it is told to stop.
    mkfifo "$TMP/held" "$TMP/release"
    ( exec {fd}<"$H/.local/bin"; flock "$fd"; echo held > "$TMP/held"; read -r _ < "$TMP/release" ) &
    read -r _ < "$TMP/held"
    run_install "$H" SCUFFED_LOCK_WAIT=1 && fail "two installs ran at the same time"
    grep -q 'Another install is still running, so nothing was changed' "$TMP/err" \
        || fail "a running install was not named: $(cat "$TMP/err")"
    [[ "$(files_of "$H")" == "$before" ]] || fail "the second install changed files"
    (sleep 1; echo go > "$TMP/release") &
    run_install "$H" SCUFFED_LOCK_WAIT=60 || fail "install did not wait: $(cat "$TMP/err")"
    grep -q 'Waiting for it to finish' "$TMP/err" || fail "install did not say it waits"
    wait
    pass "a second install waits for the first"

    # The app locks the folder for its whole update and hands the lock on.
    (
        exec 200<"$H/.local/bin"
        flock 200
        run_install "$H" SCUFFED_LOCK_WAIT=1 SCUFFED_INSTALL_LOCK_FD=200
    ) || fail "install did not use the app's lock: $(cat "$TMP/err")"
    grep -q 'Another install' "$TMP/err" && fail "install waited for the app that runs it"
    # A number that is not this folder is not the app's lock.
    (
        exec 200<"$H/.local/bin" 201<"$TMP"
        flock 200
        run_install "$H" SCUFFED_LOCK_WAIT=1 SCUFFED_INSTALL_LOCK_FD=201
    ) && fail "install took another folder's lock for its own"
    pass "an install run by the app shares the app's lock"
else
    echo "SKIP: flock is not installed" >&2
fi

# ── reading models ───────────────────────────────────────────────────────────

MODELS=.local/share/scuffed-stat-tracker/tessdata
printf 'eng model, all of it\n' > "$PKG/tessdata/eng.traineddata"
printf 'release 1\n' > "$PKG/tessdata/koverwatch.traineddata"

# A copy that stops half way, however the installer makes it.
mkdir -p "$TMP/shim-half"
for tool in cp install; do
    cat > "$TMP/shim-half/$tool" <<STUB
#!/bin/bash
for arg in "\$@"; do
    if [[ "\$arg" == "$PKG/tessdata/eng.traineddata" ]]; then
        head -c 5 "\$arg" > "\${@: -1}"
        exit 1
    fi
done
exec "$(command -v "$tool")" "\$@"
STUB
    chmod +x "$TMP/shim-half/$tool"
done
H="$TMP/home-models"
mkdir -p "$H"
run_install "$H" PATH="$TMP/shim-half:$PATH" && fail "a half copied model was reported as installed"
[[ ! -e "$H/$MODELS/eng.traineddata" ]] || fail "a half copied model is in place"
pass "a model copy that stops half way leaves no model"

printf 'eng m' > "$H/$MODELS/eng.traineddata"
run_install "$H" || fail "install failed: $(cat "$TMP/err")"
cmp -s "$PKG/tessdata/eng.traineddata" "$H/$MODELS/eng.traineddata" || fail "the cut short model was kept"
printf 'my own' > "$H/$MODELS/eng.traineddata"
run_install "$H" || fail "install failed: $(cat "$TMP/err")"
grep -qx 'my own' "$H/$MODELS/eng.traineddata" || fail "the member's own model was replaced"
pass "a cut short model from an older install is replaced, an own model is kept"

KOV="$H/$MODELS/koverwatch.traineddata"
printf 'self trained\n' > "$KOV"
run_install "$H" || fail "install failed: $(cat "$TMP/err")"
printf 'release 2\n' > "$PKG/tessdata/koverwatch.traineddata"
run_install "$H" || fail "install failed: $(cat "$TMP/err")"
grep -qx 'release 2' "$KOV" || fail "the new model is not installed"
grep -qx 'self trained' "$KOV.bak" || fail "the self trained model was lost"
grep -qx 'release 1' "$KOV.bak.1" || fail "the second backup is missing"
printf 'self trained\n' > "$KOV"
run_install "$H" || fail "install failed: $(cat "$TMP/err")"
[[ ! -e "$KOV.bak.2" ]] || fail "a model that has a backup was backed up again"
pass "each replaced model keeps its own backup"

# The folder the app's "Install reading model" looks in (core/setup.rs).
RELEASE_KOV="$H/.local/lib/scuffed-stat-tracker/tessdata/koverwatch.traineddata"
cmp -s "$PKG/tessdata/koverwatch.traineddata" "$RELEASE_KOV" || fail "no copy of the release's model for the app"
env -u PREFIX HOME="$H" bash "$H/.local/bin/scuffed-stat-tracker-uninstall" --yes 2> "$TMP/err" \
    || fail "uninstall failed: $(cat "$TMP/err")"
[[ ! -e "$H/.local/lib/scuffed-stat-tracker" ]] || fail "uninstall left the release's model"
pass "the release's model is there for the app, and uninstall removes it"

echo "all install rollback checks passed"
