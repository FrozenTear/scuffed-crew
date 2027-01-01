#!/usr/bin/env bash
# Where install.sh puts files: a build shell's BIN_DIR must not move them,
# and a bin folder that is a link must still give a tracker that loads.
set -euo pipefail
# Never reach the real user manager: install.sh, uninstall.sh and
# import-session-env.sh call `systemctl --user` through SCUFFED_SYSTEMCTL.
export SCUFFED_SYSTEMCTL=/bin/true

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
DIST="$ROOT/dist"

fail() { echo "FAIL: $*" >&2; exit 1; }
pass() { echo "PASS: $*" >&2; }

TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT
TMP="$(cd -P "$TMP" && pwd)"

PKG="$TMP/pkg"
mkdir -p "$PKG/bin" "$PKG/assets" "$PKG/lib/scuffed-stat-tracker/ocr" "$TMP/noproc"
# Stand-in for the real ELF: like the loader with an $ORIGIN runpath, it
# looks for its library next to the real file, not next to the link.
cat > "$PKG/bin/scuffed-stat-tracker" <<'STUB'
#!/bin/sh
dir="$(dirname "$(readlink -f "$0")")"
if [ ! -f "$dir/../lib/scuffed-stat-tracker/ocr/liblept.so.5" ]; then
    echo "$0: error while loading shared libraries: liblept.so.5: cannot open shared object file" >&2
    exit 127
fi
echo "scuffed-stat-tracker 0.0.0-test"
STUB
printf '%s\n' '#!/bin/sh' 'echo stat-tracker-gui' > "$PKG/bin/stat-tracker-gui"
chmod +x "$PKG/bin/"*
printf 'lib\n' > "$PKG/lib/scuffed-stat-tracker/ocr/liblept.so.5"
mkdir -p "$PKG/share/licenses/scuffed-stat-tracker"
printf 'text\n' > "$PKG/share/licenses/scuffed-stat-tracker/MIT"
cp "$ROOT/assets/"scuffed-stat-tracker{.desktop,.service,-session.service} "$PKG/assets/"
cp "$DIST/"{install.sh,uninstall.sh,install-paths.sh,systemd-unit.sh,import-session-env.sh} "$PKG/"

# $1 is HOME; more VAR=value arguments are the environment of the run.
run_install() {
    local home="$1" pkg="${INSTALL_PKG:-$PKG}"
    shift
    env -u WAYLAND_DISPLAY -u DISPLAY -u XDG_CONFIG_HOME -u PREFIX \
        HOME="$home" SCUFFED_PROC_ROOT="$TMP/noproc" "$@" \
        bash "$pkg/install.sh" 2> "$TMP/err"
}

# Uninstalls through the link and fails when a file of ours is left.
# $1 names the case, $2 is HOME; more arguments are the environment.
uninstall_leaves_nothing() {
    local what="$1" home="$2" left
    shift 2
    env -u PREFIX HOME="$home" "$@" \
        bash "$home/.local/bin/scuffed-stat-tracker-uninstall" --yes 2> "$TMP/err" \
        || fail "$what: uninstall failed: $(cat "$TMP/err")"
    # session.env is a setting and stays. update-desktop-database writes *.cache.
    left="$(find "$home" \( -type f -o -type l \) ! -path "$home/.local/bin" ! -name my-tool ! -name session.env ! -name '*.cache')"
    [[ -z "$left" ]] || fail "$what: uninstall left: $left"
    [[ -f "$home/dotfiles/bin/my-tool" ]] || fail "$what: uninstall removed a file that is not ours"
}

# HOME with ~/.local/bin linked to ~/dotfiles/bin.
linked_home() {
    mkdir -p "$1/.local" "$1/dotfiles/bin"
    ln -s ../dotfiles/bin "$1/.local/bin"
    printf 'mine\n' > "$1/dotfiles/bin/my-tool"
}

# ── a build shell's variables ────────────────────────────────────────────────

H="$TMP/home-env"
mkdir -p "$H"
run_install "$H" BIN_DIR="$TMP/stray/bin" LIB_DIR="$TMP/stray/lib" \
    DESKTOP_DIR="$TMP/stray/desktop" SYSTEMD_DIR="$TMP/stray/systemd" \
    || fail "install failed: $(cat "$TMP/err")"
[[ ! -e "$TMP/stray" ]] || fail "install followed the build shell's folders: $(find "$TMP/stray" -type f)"
[[ -x "$H/.local/bin/scuffed-stat-tracker" ]] || fail "tracker is not in ~/.local/bin"
[[ -f "$H/.config/systemd/user/scuffed-stat-tracker.service" ]] || fail "unit is not in ~/.config"
pass "BIN_DIR, LIB_DIR, DESKTOP_DIR and SYSTEMD_DIR are ignored"

H="$TMP/home-own"
mkdir -p "$H"
run_install "$H" SCUFFED_DESKTOP_DIR="$TMP/own/desktop" || fail "install failed: $(cat "$TMP/err")"
[[ -f "$TMP/own/desktop/scuffed-stat-tracker.desktop" ]] || fail "SCUFFED_DESKTOP_DIR was ignored"
pass "the SCUFFED_ names still work"

# ── ~/.local/bin is a link ───────────────────────────────────────────────────

H="$TMP/home-link"
REAL="$H/dotfiles/bin"
linked_home "$H"
run_install "$H" PATH="$H/.local/bin:$PATH" || fail "install through a link failed: $(cat "$TMP/err")"
[[ -L "$H/.local/bin" ]] || fail "the link was replaced"
"$H/.local/bin/scuffed-stat-tracker" --version > /dev/null || fail "tracker does not load through the link"
grep -qx "ExecStart=$REAL/scuffed-stat-tracker" "$H/.config/systemd/user/scuffed-stat-tracker.service" \
    || fail "unit does not start the real file"
grep -q 'not in your shell PATH' "$TMP/err" && fail "the link is on PATH, but install warned about it"
pass "a linked ~/.local/bin installs a tracker that loads"

uninstall_leaves_nothing "terminal" "$H"
pass "and the uninstaller removes it again"

# The app takes its install folder from the real path, so it uninstalls and
# updates with PREFIX=~/dotfiles.
H="$TMP/home-link-app"
linked_home "$H"
run_install "$H" || fail "install failed: $(cat "$TMP/err")"
uninstall_leaves_nothing "app folder" "$H" PREFIX="$H/dotfiles"
pass "an uninstall with the app's install folder removes everything too"

NEWER="$TMP/pkg-newer"
cp -a "$PKG" "$NEWER"
printf 'lib\n' > "$NEWER/lib/scuffed-stat-tracker/ocr/libnew.so.1"
for prefix in .local dotfiles; do
    H="$TMP/home-link-update-$prefix"
    linked_home "$H"
    run_install "$H" || fail "install failed: $(cat "$TMP/err")"
    INSTALL_PKG="$NEWER" run_install "$H" PREFIX="$H/dotfiles" PATH="$H/.local/bin:$PATH" \
        || fail "update failed: $(cat "$TMP/err")"
    grep -q 'not in your shell PATH' "$TMP/err" && fail "the link is on PATH, but the update warned about it"
    uninstall_leaves_nothing "after an app update, PREFIX=$prefix" "$H" PREFIX="$H/$prefix"
done
pass "after an update from the app, both uninstallers remove everything"

# Before this, an install through the link recorded paths under the link.
H="$TMP/home-link-old"
linked_home "$H"
mkdir -p "$H/.local/share/scuffed-stat-tracker" "$H/.local/lib/scuffed-stat-tracker/ocr"
printf 'lib\n' > "$H/.local/lib/scuffed-stat-tracker/ocr/liblept.so.5"
printf '%s\n' "$H/.local/bin/"{scuffed-stat-tracker,stat-tracker-gui,scuffed-stat-tracker-uninstall} \
    "$H/.local/lib/scuffed-stat-tracker/ocr/liblept.so.5" \
    > "$H/.local/share/scuffed-stat-tracker/install-manifest.txt"
run_install "$H" || fail "update failed: $(cat "$TMP/err")"
uninstall_leaves_nothing "older install" "$H"
pass "an older install through the link can be uninstalled after an update"

# The folder beside the real one cannot be written: fine when the system has
# the libraries, a clear answer when it does not.
SYSLIBS="$TMP/pkg-syslibs"
cp -a "$PKG" "$SYSLIBS"
printf '%s\n' '#!/bin/sh' 'echo scuffed-stat-tracker 0.0.0-test' > "$SYSLIBS/bin/scuffed-stat-tracker"
H="$TMP/home-link-readonly"
mkdir -p "$H/.local" "$H/mnt/games"
ln -s ../mnt/games "$H/.local/bin"
chmod 555 "$H/mnt"
if [[ -w "$H/mnt" ]]; then
    echo "SKIP: this user can write to a read-only folder" >&2
else
    run_install "$H" && fail "installed a tracker that cannot find its libraries"
    grep -q "Cannot write to $H/mnt/lib" "$TMP/err" || fail "read-only folder not explained: $(cat "$TMP/err")"
    tail -n 1 "$TMP/err" | grep -q 'Missing libraries: liblept.so.5' \
        || fail "missing library not named: $(cat "$TMP/err")"
    [[ ! -e "$H/mnt/games/scuffed-stat-tracker" ]] || fail "the tracker that cannot load was left"
    INSTALL_PKG="$SYSLIBS" run_install "$H" || fail "install next to a read-only folder failed: $(cat "$TMP/err")"
    "$H/.local/bin/scuffed-stat-tracker" --version > /dev/null || fail "tracker does not run"
    pass "a link into a folder with a read-only parent installs with the system's libraries"
fi
chmod 755 "$H/mnt"

H="$TMP/home-dangling"
mkdir -p "$H/.local"
ln -s ../gone/bin "$H/.local/bin"
run_install "$H" && fail "install into a dangling link reported success"
grep -q 'is a link to a folder that cannot be opened' "$TMP/err" || fail "dangling link not explained: $(cat "$TMP/err")"
pass "a link to a missing folder is named"

echo "all install folder checks passed"
