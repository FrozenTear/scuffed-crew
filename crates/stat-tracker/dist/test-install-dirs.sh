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
cp "$ROOT/assets/"scuffed-stat-tracker{.desktop,.service,-session.service} "$PKG/assets/"
cp "$DIST/"{install.sh,uninstall.sh,install-paths.sh,systemd-unit.sh,import-session-env.sh} "$PKG/"

# $1 is HOME; more VAR=value arguments are the environment of the run.
run_install() {
    local home="$1"
    shift
    env -u WAYLAND_DISPLAY -u DISPLAY -u XDG_CONFIG_HOME -u PREFIX \
        HOME="$home" SCUFFED_PROC_ROOT="$TMP/noproc" "$@" \
        bash "$PKG/install.sh" 2> "$TMP/err"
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
mkdir -p "$H/.local" "$REAL"
ln -s ../dotfiles/bin "$H/.local/bin"
printf 'mine\n' > "$REAL/my-tool"
run_install "$H" PATH="$H/.local/bin:$PATH" || fail "install through a link failed: $(cat "$TMP/err")"
[[ -L "$H/.local/bin" ]] || fail "the link was replaced"
"$H/.local/bin/scuffed-stat-tracker" --version > /dev/null || fail "tracker does not load through the link"
grep -qx "ExecStart=$REAL/scuffed-stat-tracker" "$H/.config/systemd/user/scuffed-stat-tracker.service" \
    || fail "unit does not start the real file"
grep -q 'not in your shell PATH' "$TMP/err" && fail "the link is on PATH, but install warned about it"
pass "a linked ~/.local/bin installs a tracker that loads"

env -u PREFIX HOME="$H" bash "$H/.local/bin/scuffed-stat-tracker-uninstall" --yes 2> "$TMP/err" \
    || fail "uninstall failed: $(cat "$TMP/err")"
# update-desktop-database writes the *.cache files.
left="$(find "$H/dotfiles" "$H/.local" -type f ! -name my-tool ! -name '*.cache')"
[[ -z "$left" ]] || fail "uninstall left: $left"
[[ -f "$REAL/my-tool" ]] || fail "uninstall removed a file that is not ours"
pass "and the uninstaller removes it again"

H="$TMP/home-dangling"
mkdir -p "$H/.local"
ln -s ../gone/bin "$H/.local/bin"
run_install "$H" && fail "install into a dangling link reported success"
grep -q 'is a link to a folder that cannot be opened' "$TMP/err" || fail "dangling link not explained: $(cat "$TMP/err")"
pass "a link to a missing folder is named"

echo "all install folder checks passed"
