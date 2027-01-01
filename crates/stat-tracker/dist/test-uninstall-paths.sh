#!/usr/bin/env bash
# install.sh records every file it writes. uninstall.sh removes exactly
# those manifest entries. A package owner (pacman -Qo / dpkg -S) deletes
# nothing. An extra file next to an installed file must survive. Keep-data
# leaves config.toml in place.
set -euo pipefail
# Never reach the real user manager. install.sh, uninstall.sh and
# import-session-env.sh call `systemctl --user` through SCUFFED_SYSTEMCTL;
# unset, a local run would stop and disable the developer's own tracker.
# Checks that need a recording stand-in pass their own on the command.
export SCUFFED_SYSTEMCTL=/bin/true
# Nor see a tracker package or settings of this machine.
export SCUFFED_SYSTEM_UNIT_DIRS=/nonexistent
unset XDG_CONFIG_HOME XDG_DATA_HOME

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
DIST="$ROOT/dist"
INSTALL="$DIST/install.sh"
UNINSTALL="$DIST/uninstall.sh"
PATHS="$DIST/install-paths.sh"
BOOTSTRAP="$DIST/bootstrap.sh"
HELPER="$DIST/import-session-env.sh"
UNIT_LIB="$DIST/systemd-unit.sh"

fail() { echo "FAIL: $*" >&2; exit 1; }
pass() { echo "PASS: $*" >&2; }

[[ -f "$INSTALL" && -f "$UNINSTALL" && -f "$PATHS" && -f "$BOOTSTRAP" ]] \
    || fail "missing installer files"

# shellcheck source=install-paths.sh
source "$PATHS"

TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT

FAKE_CTL="$TMP/bin/systemctl"
mkdir -p "$TMP/bin" "$TMP/noproc"
LOG="$TMP/systemctl.log"
cat > "$FAKE_CTL" << EOF
#!/bin/sh
printf '%s\n' "\$*" >> "$LOG"
if [ "\$2" = "disable" ]; then
    unit="$TMP/home/.config/systemd/user/scuffed-stat-tracker.service"
    if [ ! -f "\$unit" ]; then
        echo "UNIT MISSING" >> "$LOG"
        exit 1
    fi
fi
exit 0
EOF
chmod +x "$FAKE_CTL"

stage_pkg() {
    local pkg="$1"
    mkdir -p "$pkg/bin" "$pkg/assets" "$pkg/lib/scuffed-stat-tracker/ocr" \
        "$pkg/share/licenses/scuffed-stat-tracker"
    printf 'license-fixture\n' > "$pkg/share/licenses/scuffed-stat-tracker/NOTICE.txt"
    printf '%s\n' '#!/bin/sh' 'echo scuffed-stat-tracker 0.0.0-test' > "$pkg/bin/scuffed-stat-tracker"
    printf '%s\n' '#!/bin/sh' 'echo stat-tracker-gui' > "$pkg/bin/stat-tracker-gui"
    chmod +x "$pkg/bin/scuffed-stat-tracker" "$pkg/bin/stat-tracker-gui"
    printf 'ocr-lib\n' > "$pkg/lib/scuffed-stat-tracker/ocr/liblept.so.5"
    cp "$ROOT/assets/scuffed-stat-tracker.desktop" \
        "$ROOT/assets/scuffed-stat-tracker.service" \
        "$ROOT/assets/scuffed-stat-tracker-session.service" \
        "$pkg/assets/"
    cp "$INSTALL" "$pkg/install.sh"
    cp "$UNINSTALL" "$pkg/uninstall.sh"
    cp "$PATHS" "$pkg/install-paths.sh"
    cp "$HELPER" "$UNIT_LIB" "$pkg/"
    chmod +x "$pkg/install.sh" "$pkg/uninstall.sh" "$pkg/import-session-env.sh"
}

run_install() {
    local home="$1" prefix="$2"
    env -u WAYLAND_DISPLAY -u DISPLAY -u XDG_CURRENT_DESKTOP -u XDG_SESSION_TYPE \
        HOME="$home" \
        PREFIX="$prefix" \
        SCUFFED_PROC_ROOT="$TMP/noproc" \
        SCUFFED_SYSTEMCTL="$FAKE_CTL" \
        bash "$PKG/install.sh"
}

# Every file install.sh records must be an expanded list path, or a
# file inside the listed library directory.
assert_manifest_matches_list() {
    local home="$1" prefix="$2" manifest="$3" line cat when path covered
    [[ -f "$manifest" ]] || fail "no manifest at $manifest"
    while IFS= read -r line || [[ -n "$line" ]]; do
        [[ -n "$line" ]] || continue
        covered=0
        while read -r cat when path; do
            if [[ "$line" == "$path" ]]; then
                covered=1
                break
            fi
            if [[ "$cat" == "libdir" || "$cat" == "licenses" ]] && [[ "$line" == "$path"/* ]]; then
                covered=1
                break
            fi
        done < <(expanded_install_paths "$home" "$prefix")
        [[ "$covered" -eq 1 ]] || fail "manifest path is not in the install list: $line"
    done < "$manifest"
}

plant_canaries() {
    local home="$1" prefix="$2"
    printf 'keep\n' > "$home/keep-me"
    printf 'other-bin\n' > "$prefix/bin/other-tool"
    mkdir -p "$prefix/lib" "$home/.config/other-app" \
        "$home/.local/share/applications" \
        "$home/.config/systemd/user" \
        "$home/.local/share/scuffed-stat-tracker/stats.surrealkv" \
        "$home/.local/share/scuffed-stat-tracker/debug" \
        "$home/.local/share/scuffed-stat-tracker/shadow" \
        "$home/.config/scuffed-stat-tracker"
    printf 'other-lib\n' > "$prefix/lib/libother.so"
    printf 'other-app\n' > "$home/.config/other-app/file"
    printf 'mime\n' > "$home/.local/share/applications/mimeinfo.cache"
    printf '[Unit]\nDescription=not ours\n' > "$home/.config/systemd/user/some-other.service"
    printf 'games\n' > "$home/.local/share/scuffed-stat-tracker/stats.surrealkv/db"
    printf 'crop\n' > "$home/.local/share/scuffed-stat-tracker/debug/crop.png"
    printf 'shadow\n' > "$home/.local/share/scuffed-stat-tracker/shadow/digits.jsonl"
    printf 'sync_token = "secret-token"\n' > "$home/.config/scuffed-stat-tracker/config.toml"
    # Recorded in the manifest on purpose. Still kept unless --purge.
    printf '%s\n' "$home/.config/scuffed-stat-tracker/config.toml" \
        >> "$prefix/share/scuffed-stat-tracker/install-manifest.txt"
    # Sits next to the installed GUI binary and is not in the manifest.
    printf 'neighbor\n' > "$prefix/bin/neighbor-tool"
}

assert_canaries() {
    local home="$1" prefix="$2"
    [[ "$(cat "$home/keep-me")" == "keep" ]] || fail "canary outside HOME root was touched"
    [[ -f "$prefix/bin/other-tool" ]] || fail "unrelated binary in PREFIX/bin was removed"
    [[ "$(cat "$prefix/bin/neighbor-tool")" == "neighbor" ]] \
        || fail "extra file next to the installed binary was removed"
    [[ -f "$prefix/lib/libother.so" ]] || fail "unrelated library in PREFIX/lib was removed"
    [[ -f "$home/.config/other-app/file" ]] || fail "unrelated config was removed"
    [[ -f "$home/.local/share/applications/mimeinfo.cache" ]] || fail "desktop cache outside the list was removed"
    [[ -f "$home/.config/systemd/user/some-other.service" ]] || fail "unrelated user unit was removed"
}

assert_removed_install() {
    local home="$1" prefix="$2"
    [[ ! -e "$prefix/bin/scuffed-stat-tracker" ]] || fail "daemon binary survived"
    [[ ! -e "$prefix/bin/stat-tracker-gui" ]] || fail "GUI binary survived"
    [[ ! -e "$prefix/bin/scuffed-stat-tracker-uninstall" ]] || fail "uninstaller survived"
    [[ ! -e "$prefix/lib/scuffed-stat-tracker" ]] || fail "library directory survived"
    [[ ! -e "$prefix/share/licenses/scuffed-stat-tracker/NOTICE.txt" ]] || fail "license file survived"
    [[ ! -e "$prefix/share/licenses/scuffed-stat-tracker" ]] || fail "license tree survived"
    [[ ! -e "$home/.local/share/applications/scuffed-stat-tracker.desktop" ]] || fail "desktop entry survived"
    [[ ! -e "$home/.config/systemd/user/scuffed-stat-tracker.service" ]] || fail "systemd unit survived"
    [[ ! -e "$home/.config/systemd/user/scuffed-stat-tracker-session.service" ]] || fail "session unit survived"
}

assert_data_kept() {
    local home="$1"
    [[ -d "$home/.local/share/scuffed-stat-tracker" ]] || fail "data dir was removed in keep-data mode"
    [[ -f "$home/.local/share/scuffed-stat-tracker/stats.surrealkv/db" ]] || fail "games database was removed"
    [[ -f "$home/.local/share/scuffed-stat-tracker/debug/crop.png" ]] || fail "debug crop was removed"
    [[ -f "$home/.local/share/scuffed-stat-tracker/shadow/digits.jsonl" ]] || fail "shadow log was removed"
    [[ -f "$home/.config/scuffed-stat-tracker/config.toml" ]] || fail "config was removed"
    grep -q 'secret-token' "$home/.config/scuffed-stat-tracker/config.toml" \
        || fail "sync token was removed"
}

PKG="$TMP/pkg"
HOME_DIR="$TMP/home"
PREFIX="$HOME_DIR/.local"
stage_pkg "$PKG"
mkdir -p "$HOME_DIR"
run_install "$HOME_DIR" "$PREFIX"

MANIFEST="$PREFIX/share/scuffed-stat-tracker/install-manifest.txt"
assert_manifest_matches_list "$HOME_DIR" "$PREFIX" "$MANIFEST"

# Full install creates every always path except the enable symlink and
# the optional data_dir drop-in.
while read -r cat when path; do
    case "$cat" in
        autostart|dropin) continue ;;
    esac
    if [[ "$when" == "always" ]]; then
        if [[ "$cat" == "libdir" ]]; then
            [[ -d "$path" ]] || fail "install did not create library dir $path"
        else
            [[ -e "$path" ]] || fail "install did not create $cat $path"
        fi
    fi
done < <(expanded_install_paths "$HOME_DIR" "$PREFIX" always)
pass "install paths match the shared list"

plant_canaries "$HOME_DIR" "$PREFIX"
: > "$LOG"
env HOME="$HOME_DIR" PREFIX="$PREFIX" \
    STAT_TRACKER_PREFIX="$PREFIX" \
    SCUFFED_SYSTEMCTL="$FAKE_CTL" \
    bash "$BOOTSTRAP" --uninstall --yes >/dev/null

grep -q 'disable --now scuffed-stat-tracker.service' "$LOG" \
    || fail "systemd unit was not disabled before removal. log: $(cat "$LOG")"
grep -q 'disable --now scuffed-stat-tracker.timer' "$LOG" \
    || fail "timer was not disabled before removal. log: $(cat "$LOG")"
if grep -q 'UNIT MISSING' "$LOG"; then
    fail "disable ran after the unit file was deleted"
fi
assert_removed_install "$HOME_DIR" "$PREFIX"
assert_data_kept "$HOME_DIR"
assert_canaries "$HOME_DIR" "$PREFIX"
pass "bootstrap.sh --uninstall keeps data and leaves the neighbor file"

# Purge removes the data dir and config, still nothing outside the list.
run_install "$HOME_DIR" "$PREFIX"
plant_canaries "$HOME_DIR" "$PREFIX"
env HOME="$HOME_DIR" PREFIX="$PREFIX" \
    SCUFFED_SYSTEMCTL="$FAKE_CTL" \
    bash "$UNINSTALL" --purge --yes >/dev/null
[[ ! -e "$HOME_DIR/.local/share/scuffed-stat-tracker" ]] || fail "purge left the data dir"
[[ ! -e "$HOME_DIR/.config/scuffed-stat-tracker" ]] || fail "purge left the config dir"
assert_canaries "$HOME_DIR" "$PREFIX"
pass "purge removes data and config only"

# Package-owned install: print the command, delete nothing.
run_install "$HOME_DIR" "$PREFIX"
plant_canaries "$HOME_DIR" "$PREFIX"
mkdir -p "$TMP/fakepac"
cat > "$TMP/fakepac/pacman" << 'EOF'
#!/bin/sh
if [ "$1" = "-Qo" ]; then
    echo "$2 is owned by scuffed-stat-tracker 1.0-1"
    exit 0
fi
exit 1
EOF
chmod +x "$TMP/fakepac/pacman"
pac_out="$(env HOME="$HOME_DIR" PREFIX="$PREFIX" PATH="$TMP/fakepac:$PATH" \
    SCUFFED_SYSTEMCTL="$FAKE_CTL" \
    bash "$UNINSTALL" --purge --yes)"
[[ "$pac_out" == "sudo pacman -R scuffed-stat-tracker" ]] \
    || fail "pacman command was '$pac_out'"
[[ -x "$PREFIX/bin/stat-tracker-gui" ]] || fail "package-owned GUI was deleted"
[[ -f "$HOME_DIR/.local/share/scuffed-stat-tracker/stats.surrealkv/db" ]] \
    || fail "package-owned uninstall deleted the games database"
assert_canaries "$HOME_DIR" "$PREFIX"
pass "pacman install prints sudo pacman -R and deletes nothing"

# apt/dpkg install, including a .deb. Same rule.
mkdir -p "$TMP/fakedeb"
cat > "$TMP/fakedeb/dpkg" << 'EOF'
#!/bin/sh
if [ "$1" = "-S" ]; then
    echo "scuffed-stat-tracker: $2"
    exit 0
fi
exit 1
EOF
chmod +x "$TMP/fakedeb/dpkg"
apt_out="$(env HOME="$HOME_DIR" PREFIX="$PREFIX" PATH="$TMP/fakedeb:$PATH" \
    SCUFFED_SYSTEMCTL="$FAKE_CTL" \
    bash "$UNINSTALL" --purge --yes)"
[[ "$apt_out" == "sudo apt remove scuffed-stat-tracker" ]] \
    || fail "apt command was '$apt_out'"
[[ -x "$PREFIX/bin/scuffed-stat-tracker" ]] || fail "dpkg-owned daemon was deleted"
pass "dpkg install prints sudo apt remove and deletes nothing"

# A file sitting next to a recorded library, not in the manifest, survives.
# The library file itself is removed. The directory stays because it is not empty.
run_install "$HOME_DIR" "$PREFIX"
printf 'neighbor-lib\n' > "$PREFIX/lib/scuffed-stat-tracker/ocr/neighbor.so"
env HOME="$HOME_DIR" PREFIX="$PREFIX" \
    SCUFFED_SYSTEMCTL="$FAKE_CTL" \
    bash "$UNINSTALL" --yes >/dev/null
[[ -f "$PREFIX/lib/scuffed-stat-tracker/ocr/neighbor.so" ]] \
    || fail "extra file next to a bundled library was removed"
[[ ! -e "$PREFIX/lib/scuffed-stat-tracker/ocr/liblept.so.5" ]] \
    || fail "recorded library survived"
[[ ! -e "$PREFIX/bin/stat-tracker-gui" ]] || fail "recorded GUI survived"
pass "extra file next to a recorded library survives"

# libtesseract.so.4 is the one unlisted file uninstall still removes.
# A neighbor file in the same directory stays.
run_install "$HOME_DIR" "$PREFIX"
printf 'old4\n' > "$PREFIX/lib/scuffed-stat-tracker/ocr/libtesseract.so.4"
printf 'old4real\n' > "$PREFIX/lib/scuffed-stat-tracker/ocr/libtesseract.so.4.0.1"
printf 'neighbor-lib\n' > "$PREFIX/lib/scuffed-stat-tracker/ocr/neighbor.so"
env HOME="$HOME_DIR" PREFIX="$PREFIX" \
    SCUFFED_SYSTEMCTL="$FAKE_CTL" \
    bash "$UNINSTALL" --yes >/dev/null
[[ ! -e "$PREFIX/lib/scuffed-stat-tracker/ocr/libtesseract.so.4" ]] \
    || fail "unlisted libtesseract.so.4 survived uninstall"
[[ ! -e "$PREFIX/lib/scuffed-stat-tracker/ocr/libtesseract.so.4.0.1" ]] \
    || fail "unlisted libtesseract.so.4.0.1 survived uninstall"
[[ -f "$PREFIX/lib/scuffed-stat-tracker/ocr/neighbor.so" ]] \
    || fail "neighbor library was removed with the tesseract 4 leftover"
pass "uninstall removes leftover libtesseract.so.4 that the manifest omitted"

# SIGKILL cannot trap the installer's stage removal. Uninstall removes
# that stage and the hidden previous binaries, and leaves other names.
run_install "$HOME_DIR" "$PREFIX"
mkdir -p "$PREFIX/lib/.scuffed-stat-tracker-smoke/bin"
printf 'staged\n' > "$PREFIX/lib/.scuffed-stat-tracker-smoke/bin/scuffed-stat-tracker"
printf 'held-daemon\n' > "$PREFIX/bin/.scuffed-stat-tracker.previous"
printf 'held-gui\n' > "$PREFIX/bin/.stat-tracker-gui.previous"
printf 'neighbor\n' > "$PREFIX/bin/neighbor-tool"
printf 'keep\n' > "$PREFIX/lib/.keep-me"
env HOME="$HOME_DIR" PREFIX="$PREFIX" \
    SCUFFED_SYSTEMCTL="$FAKE_CTL" \
    bash "$UNINSTALL" --yes >/dev/null
[[ ! -e "$PREFIX/lib/.scuffed-stat-tracker-smoke" ]] \
    || fail "load-check stage survived uninstall"
[[ ! -e "$PREFIX/bin/.scuffed-stat-tracker.previous" ]] \
    || fail "previous daemon survived uninstall"
[[ ! -e "$PREFIX/bin/.stat-tracker-gui.previous" ]] \
    || fail "previous desktop app survived uninstall"
[[ "$(cat "$PREFIX/bin/neighbor-tool")" == "neighbor" ]] \
    || fail "neighbor next to a previous binary was removed"
[[ "$(cat "$PREFIX/lib/.keep-me")" == "keep" ]] \
    || fail "unrelated dotfile under lib was removed"
pass "uninstall removes the load-check stage and the previous binaries"

# No manifest: show the fixed list, remove those paths, leave the neighbor
# and config.toml.
run_install "$HOME_DIR" "$PREFIX"
rm -f "$MANIFEST"
printf 'neighbor\n' > "$PREFIX/bin/neighbor-tool"
printf 'other-license\n' > "$PREFIX/share/licenses/other-pkg-LICENSE"
printf 'sync_token = "secret-token"\n' > "$HOME_DIR/.config/scuffed-stat-tracker/config.toml"
env HOME="$HOME_DIR" PREFIX="$PREFIX" \
    SCUFFED_SYSTEMCTL="$FAKE_CTL" \
    bash "$UNINSTALL" --yes >/dev/null 2>"$TMP/fallback.err"
grep -q 'No install manifest' "$TMP/fallback.err" \
    || fail "fallback did not say the manifest was missing: $(cat "$TMP/fallback.err")"
grep -q "$PREFIX/bin/stat-tracker-gui" "$TMP/fallback.err" \
    || fail "fallback did not show the fixed list"
[[ ! -e "$PREFIX/bin/stat-tracker-gui" ]] || fail "fallback left the GUI"
[[ "$(cat "$PREFIX/bin/neighbor-tool")" == "neighbor" ]] \
    || fail "fallback removed the neighbor file"
[[ -f "$HOME_DIR/.config/scuffed-stat-tracker/config.toml" ]] \
    || fail "fallback removed config.toml"
[[ ! -e "$PREFIX/share/licenses/scuffed-stat-tracker" ]] \
    || fail "fallback left the license tree"
[[ "$(cat "$PREFIX/share/licenses/other-pkg-LICENSE")" == "other-license" ]] \
    || fail "fallback removed an unrelated license file"
pass "missing manifest shows the fixed list and leaves config.toml"

# Ownership, not the path. A prefix whose path contains /usr/bin is still
# removed when no package owns the binary, and left alone when pacman does.
if grep -q 'is_system_install_path' "$UNINSTALL"; then
    fail "uninstall.sh still classifies installs by path"
fi
USR_PREFIX="$TMP/usr"
run_install "$HOME_DIR" "$USR_PREFIX"
printf 'neighbor\n' > "$USR_PREFIX/bin/neighbor-tool"
env HOME="$HOME_DIR" PREFIX="$USR_PREFIX" PATH="$TMP/bin:/usr/bin:/bin" \
    SCUFFED_SYSTEMCTL="$FAKE_CTL" \
    bash "$UNINSTALL" --yes >/dev/null
[[ ! -e "$USR_PREFIX/bin/stat-tracker-gui" ]] \
    || fail "unmanaged /usr-like prefix was not uninstalled"
[[ "$(cat "$USR_PREFIX/bin/neighbor-tool")" == "neighbor" ]] \
    || fail "neighbor next to a /usr-like install was removed"
run_install "$HOME_DIR" "$USR_PREFIX"
printf 'neighbor\n' > "$USR_PREFIX/bin/neighbor-tool"
owned="$(env HOME="$HOME_DIR" PREFIX="$USR_PREFIX" PATH="$TMP/fakepac:/usr/bin:/bin" \
    SCUFFED_SYSTEMCTL="$FAKE_CTL" \
    bash "$UNINSTALL" --purge --yes)"
[[ "$owned" == "sudo pacman -R scuffed-stat-tracker" ]] \
    || fail "package owner on a /usr-like path was '$owned'"
[[ -x "$USR_PREFIX/bin/stat-tracker-gui" ]] \
    || fail "package-owned binary under a /usr-like path was deleted"
[[ -f "$USR_PREFIX/bin/neighbor-tool" ]] \
    || fail "package-owned uninstall deleted the neighbor"
pass "package ownership is what blocks removal, not the path"

# A manifest line outside home, or one that uses .., must not be deleted.
run_install "$HOME_DIR" "$PREFIX"
OUTSIDE="$TMP/outside-secret"
ESCAPED="$TMP/escaped"
printf 'secret\n' > "$OUTSIDE"
printf 'escaped\n' > "$ESCAPED"
etc_before=0
[[ -e /etc/x ]] && etc_before=1
{
    printf '\n/etc/x\n'
    printf '%s\n' "$PREFIX/bin/../../escaped"
    printf '%s\n' "$OUTSIDE"
} >> "$MANIFEST"
env HOME="$HOME_DIR" PREFIX="$PREFIX" \
    SCUFFED_SYSTEMCTL="$FAKE_CTL" \
    bash "$UNINSTALL" --yes >/dev/null
[[ "$(cat "$OUTSIDE")" == "secret" ]] || fail "manifest line outside home was deleted"
[[ "$(cat "$ESCAPED")" == "escaped" ]] || fail "manifest line with .. was deleted"
etc_after=0
[[ -e /etc/x ]] && etc_after=1
[[ "$etc_before" == "$etc_after" ]] || fail "manifest line /etc/x changed that file"
[[ ! -e "$PREFIX/bin/stat-tracker-gui" ]] || fail "a safe manifest line was not removed"
pass "manifest lines outside home or with .. are not removed"

# A manifest still lists the files and waits for yes. No answer removes nothing
# and does not stop the service.
run_install "$HOME_DIR" "$PREFIX"
: > "$LOG"
cancel_out="$(printf 'n\n' | env HOME="$HOME_DIR" PREFIX="$PREFIX" \
    SCUFFED_SYSTEMCTL="$FAKE_CTL" \
    bash "$UNINSTALL" 2>&1)"
printf '%s\n' "$cancel_out" | grep -q "$PREFIX/bin/stat-tracker-gui" \
    || fail "manifest uninstall did not list the files: $cancel_out"
printf '%s\n' "$cancel_out" | grep -q 'Uninstall cancelled' \
    || fail "declining did not cancel: $cancel_out"
[[ -x "$PREFIX/bin/stat-tracker-gui" ]] || fail "declining removed the GUI"
if grep -q 'disable --now' "$LOG"; then
    fail "declining stopped the service. log: $(cat "$LOG")"
fi
printf 'y\n' | env HOME="$HOME_DIR" PREFIX="$PREFIX" \
    SCUFFED_SYSTEMCTL="$FAKE_CTL" \
    bash "$UNINSTALL" >/dev/null
[[ ! -e "$PREFIX/bin/stat-tracker-gui" ]] || fail "confirming left the GUI"
pass "manifest uninstall lists files and asks before removing them"

# If the service is still running, remove nothing.
run_install "$HOME_DIR" "$PREFIX"
ACTIVE_CTL="$TMP/bin/systemctl-active"
cat > "$ACTIVE_CTL" << 'EOF'
#!/bin/sh
echo active
exit 0
EOF
chmod +x "$ACTIVE_CTL"
set +e
env HOME="$HOME_DIR" PREFIX="$PREFIX" \
    SCUFFED_SYSTEMCTL="$ACTIVE_CTL" \
    bash "$UNINSTALL" --yes >/dev/null 2>"$TMP/active.err"
active_code=$?
set -e
[[ "$active_code" -ne 0 ]] || fail "a still-running tracker exited 0"
grep -q 'still running' "$TMP/active.err" \
    || fail "still-running message missing: $(cat "$TMP/active.err")"
[[ -x "$PREFIX/bin/stat-tracker-gui" ]] || fail "a still-running tracker was uninstalled"
pass "a tracker that is still running is not uninstalled"

# A parent that is itself a symlink is not followed. The file stays, and
# the script does not say the uninstall finished.
run_install "$HOME_DIR" "$PREFIX"
mv "$PREFIX/bin" "$PREFIX/real-bin"
ln -s "$PREFIX/real-bin" "$PREFIX/bin"
set +e
env HOME="$HOME_DIR" PREFIX="$PREFIX" \
    SCUFFED_SYSTEMCTL="$FAKE_CTL" \
    bash "$UNINSTALL" --yes >/dev/null 2>"$TMP/symlink.err"
link_code=$?
set -e
[[ "$link_code" -ne 0 ]] || fail "a symlinked bin directory exited 0"
grep -q 'Still there' "$TMP/symlink.err" \
    || fail "symlinked bin was not reported: $(cat "$TMP/symlink.err")"
if grep -q 'Uninstall complete' "$TMP/symlink.err"; then
    fail "symlinked bin said uninstall was complete"
fi
[[ -f "$PREFIX/real-bin/stat-tracker-gui" ]] \
    || fail "file behind a symlinked bin directory was removed"
rm -rf "$PREFIX/bin" "$PREFIX/real-bin"
pass "a symlinked parent is reported as still there"

# /home as a symlink (Silverblue) still removes the real files.
LINK_BASE="$TMP/silverblue"
mkdir -p "$LINK_BASE/var/home/user"
ln -s "$LINK_BASE/var/home" "$LINK_BASE/home"
LINK_HOME="$LINK_BASE/home/user"
LINK_PREFIX="$LINK_HOME/.local"
run_install "$LINK_HOME" "$LINK_PREFIX"
env HOME="$LINK_HOME" PREFIX="$LINK_PREFIX" \
    SCUFFED_SYSTEMCTL=/bin/true \
    bash "$UNINSTALL" --yes >/dev/null
[[ ! -e "$LINK_PREFIX/bin/stat-tracker-gui" ]] \
    || fail "home symlink left the GUI in place"
[[ ! -e "$LINK_BASE/var/home/user/.local/bin/stat-tracker-gui" ]] \
    || fail "home symlink left the real GUI in place"
pass "a symlinked home folder still removes the tracker files"

# The package command is printed once.
run_install "$HOME_DIR" "$PREFIX"
pac_both="$(env HOME="$HOME_DIR" PREFIX="$PREFIX" PATH="$TMP/fakepac:$PATH" \
    SCUFFED_SYSTEMCTL="$FAKE_CTL" \
    bash "$UNINSTALL" --yes 2>&1)"
pac_count="$(printf '%s\n' "$pac_both" | grep -c 'sudo pacman -R scuffed-stat-tracker' || true)"
[[ "$pac_count" -eq 1 ]] || fail "package command was printed $pac_count times: $pac_both"
pass "package remove command is printed once"

# --purge follows data-dir.conf, and only tracker files inside a broad folder.
write_dropin() {
    local home="$1" data="$2"
    local drop="$home/.config/systemd/user/scuffed-stat-tracker.service.d/data-dir.conf"
    mkdir -p "$(dirname "$drop")"
    cat > "$drop" << EOF
# scuffed-stat-tracker data_dir drop-in
[Service]
ReadWritePaths=-$data
EOF
}
for broad in ".config" "Documents" "Games"; do
    run_install "$HOME_DIR" "$PREFIX"
    DATA="$HOME_DIR/$broad"
    mkdir -p "$DATA/stats.surrealkv" "$DATA/other-app" "$HOME_DIR/.local/share/scuffed-stat-tracker/stats.surrealkv"
    printf 'games\n' > "$DATA/stats.surrealkv/db"
    mkdir -p "$DATA/stats.surrealkv.pre-timeline-20261029_101500"
    printf 'games\n' > "$DATA/stats.surrealkv.pre-timeline-20261029_101500/db"
    # The saved permission to record the screen, and small files (S5).
    small=(screencast-restore-token screencast-restore-token-window.tmp perf.log.1
        pregame-summary.log stat_reads.json seasons.json kwin_focus.js .write-probe
        companion_page.json companion_page.json.4711.0.tmp companion_toggle)
    for name in "${small[@]}"; do
        printf 'x\n' > "$DATA/$name"
    done
    mkdir -p "$DATA/templates-kept/hero-v2"
    printf 'stay\n' > "$DATA/keep-me.txt"
    printf 'other\n' > "$DATA/other-app/file"
    printf 'default\n' > "$HOME_DIR/.local/share/scuffed-stat-tracker/stats.surrealkv/db"
    write_dropin "$HOME_DIR" "$DATA"
    env HOME="$HOME_DIR" PREFIX="$PREFIX" \
        SCUFFED_SYSTEMCTL="$FAKE_CTL" \
        bash "$UNINSTALL" --purge --yes >/dev/null
    [[ -d "$DATA" ]] || fail "$broad folder was removed"
    [[ "$(cat "$DATA/keep-me.txt")" == "stay" ]] || fail "$broad neighbor was removed"
    [[ "$(cat "$DATA/other-app/file")" == "other" ]] || fail "$broad other app was removed"
    [[ ! -e "$DATA/stats.surrealkv" ]] || fail "$broad tracker database was left"
    [[ ! -e "$DATA/stats.surrealkv.pre-timeline-20261029_101500" ]] \
        || fail "$broad hero-timeline backup was left"
    for name in "${small[@]}"; do
        [[ ! -e "$DATA/$name" ]] || fail "$broad $name was left"
    done
    [[ -d "$DATA/templates-kept/hero-v2" ]] || fail "$broad kept reader pack was removed"
    [[ "$(cat "$HOME_DIR/.local/share/scuffed-stat-tracker/stats.surrealkv/db")" == "default" ]] \
        || fail "default saved games were removed while purging $broad"
    [[ -d "$PREFIX" ]] || fail "install folder was removed while purging $broad"
done
pass "purge uses data-dir.conf and leaves other files in broad folders"

# A link under a tracker name is not followed and does not stop the purge:
# the games and the settings go, and the link is named.
run_install "$HOME_DIR" "$PREFIX"
plant_canaries "$HOME_DIR" "$PREFIX"
rm -rf "$HOME_DIR/.config/systemd/user/scuffed-stat-tracker.service.d"
DATA="$HOME_DIR/.local/share/scuffed-stat-tracker"
printf 'not ours\n' > "$TMP/linked-log"
ln -s "$TMP/linked-log" "$DATA/perf.log"
set +e
env HOME="$HOME_DIR" PREFIX="$PREFIX" \
    SCUFFED_SYSTEMCTL="$FAKE_CTL" \
    bash "$UNINSTALL" --purge --yes >/dev/null 2>"$TMP/purge-link.err"
link_code=$?
set -e
[[ "$link_code" -ne 0 ]] || fail "a purge that left a link exited 0"
grep -q "Still there: $DATA/perf.log\." "$TMP/purge-link.err" \
    || fail "the link was not named: $(cat "$TMP/purge-link.err")"
[[ ! -e "$DATA/stats.surrealkv" ]] || fail "a link stopped the purge of the games"
[[ ! -e "$HOME_DIR/.config/scuffed-stat-tracker/config.toml" ]] \
    || fail "a link stopped the purge of the settings"
[[ "$(cat "$TMP/linked-log")" == "not ours" ]] || fail "purge followed a link"
rm -f "$DATA/perf.log"
pass "a link in the data folder does not stop the purge"

# Private learned folders (private/own-name and private/hud-own-hero) go on
# every uninstall, with the saved games kept. A neighbor in private/ stays,
# a linked private folder is not followed, and --purge takes them too.
DATA="$HOME_DIR/.local/share/scuffed-stat-tracker"
for spec in "own-name:seeds.json" "hud-own-hero:cache.json"; do
    PRIV_NAME="${spec%%:*}"
    PRIV_FILE="${spec#*:}"
    SEED="$DATA/private/$PRIV_NAME"

    run_install "$HOME_DIR" "$PREFIX"
    plant_canaries "$HOME_DIR" "$PREFIX"
    mkdir -p "$SEED"
    printf 'seed\n' > "$SEED/$PRIV_FILE"
    env HOME="$HOME_DIR" PREFIX="$PREFIX" \
        SCUFFED_SYSTEMCTL="$FAKE_CTL" \
        bash "$UNINSTALL" --yes >/dev/null
    [[ ! -e "$SEED" ]] || fail "$PRIV_NAME survived a keep-data uninstall"
    [[ ! -e "$DATA/private" ]] || fail "the empty private folder was left after removing $PRIV_NAME"
    assert_data_kept "$HOME_DIR"
    assert_canaries "$HOME_DIR" "$PREFIX"

    run_install "$HOME_DIR" "$PREFIX"
    mkdir -p "$SEED"
    printf 'seed\n' > "$SEED/$PRIV_FILE"
    printf 'mine\n' > "$DATA/private/keep.txt"
    env HOME="$HOME_DIR" PREFIX="$PREFIX" \
        SCUFFED_SYSTEMCTL="$FAKE_CTL" \
        bash "$UNINSTALL" --yes >/dev/null
    [[ ! -e "$SEED" ]] || fail "$PRIV_NAME survived next to another file"
    [[ "$(cat "$DATA/private/keep.txt")" == "mine" ]] || fail "a neighbor in private/ was removed ($PRIV_NAME)"
    assert_data_kept "$HOME_DIR"

    rm -rf "$DATA/private" "$TMP/elsewhere"
    mkdir -p "$TMP/elsewhere/$PRIV_NAME"
    printf 'not ours\n' > "$TMP/elsewhere/$PRIV_NAME/$PRIV_FILE"
    ln -s "$TMP/elsewhere" "$DATA/private"
    run_install "$HOME_DIR" "$PREFIX"
    env HOME="$HOME_DIR" PREFIX="$PREFIX" \
        SCUFFED_SYSTEMCTL="$FAKE_CTL" \
        bash "$UNINSTALL" --yes >/dev/null 2>&1
    [[ "$(cat "$TMP/elsewhere/$PRIV_NAME/$PRIV_FILE")" == "not ours" ]] \
        || fail "$PRIV_NAME removal followed a linked private folder"
    rm -f "$DATA/private"

    run_install "$HOME_DIR" "$PREFIX"
    plant_canaries "$HOME_DIR" "$PREFIX"
    mkdir -p "$SEED"
    printf 'seed\n' > "$SEED/$PRIV_FILE"
    env HOME="$HOME_DIR" PREFIX="$PREFIX" \
        SCUFFED_SYSTEMCTL="$FAKE_CTL" \
        bash "$UNINSTALL" --purge --yes >/dev/null
    [[ ! -e "$DATA" ]] || fail "purge left the data dir with $PRIV_NAME in it"
done

# Both private folders present together are both removed on keep-data uninstall.
run_install "$HOME_DIR" "$PREFIX"
plant_canaries "$HOME_DIR" "$PREFIX"
mkdir -p "$DATA/private/own-name" "$DATA/private/hud-own-hero"
printf 'seed\n' > "$DATA/private/own-name/seeds.json"
printf 'cache\n' > "$DATA/private/hud-own-hero/cache.json"
printf 'cache\n' > "$DATA/private/hud-own-hero/cache.bin"
env HOME="$HOME_DIR" PREFIX="$PREFIX" \
    SCUFFED_SYSTEMCTL="$FAKE_CTL" \
    bash "$UNINSTALL" --yes >/dev/null
[[ ! -e "$DATA/private/own-name" ]] || fail "own-name survived combined keep-data uninstall"
[[ ! -e "$DATA/private/hud-own-hero" ]] || fail "hud-own-hero survived combined keep-data uninstall"
[[ ! -e "$DATA/private" ]] || fail "empty private folder left after combined removal"
assert_data_kept "$HOME_DIR"
assert_canaries "$HOME_DIR" "$PREFIX"
pass "private/own-name and private/hud-own-hero are removed on every uninstall"

# The private-folder step deletes only inside the home and install folders,
# and never through a link. A saved-games folder outside home (data-dir.conf),
# or one that is itself a link, keeps both private folders and says so.
for spec in "own-name:seeds.json" "hud-own-hero:cache.json"; do
    PRIV_NAME="${spec%%:*}"
    PRIV_FILE="${spec#*:}"

    OUTSIDE="$TMP/outside-data-$PRIV_NAME"
    run_install "$HOME_DIR" "$PREFIX"
    mkdir -p "$OUTSIDE/private/$PRIV_NAME"
    printf 'seed\n' > "$OUTSIDE/private/$PRIV_NAME/$PRIV_FILE"
    write_dropin "$HOME_DIR" "$OUTSIDE"
    out="$(env HOME="$HOME_DIR" PREFIX="$PREFIX" \
        SCUFFED_SYSTEMCTL="$FAKE_CTL" \
        bash "$UNINSTALL" --yes 2>&1 >/dev/null)"
    [[ "$(cat "$OUTSIDE/private/$PRIV_NAME/$PRIV_FILE")" == "seed" ]] \
        || fail "$PRIV_NAME removal reached a folder outside home"
    grep -q 'delete it by hand' <<< "$out" || fail "no hint for $PRIV_NAME left outside home"

    REAL="$HOME_DIR/real-data-$PRIV_NAME"
    LINKED="$HOME_DIR/linked-data-$PRIV_NAME"
    run_install "$HOME_DIR" "$PREFIX"
    mkdir -p "$REAL/private/$PRIV_NAME"
    printf 'seed\n' > "$REAL/private/$PRIV_NAME/$PRIV_FILE"
    ln -s "$REAL" "$LINKED"
    write_dropin "$HOME_DIR" "$LINKED"
    out="$(env HOME="$HOME_DIR" PREFIX="$PREFIX" \
        SCUFFED_SYSTEMCTL="$FAKE_CTL" \
        bash "$UNINSTALL" --yes 2>&1 >/dev/null)"
    [[ "$(cat "$REAL/private/$PRIV_NAME/$PRIV_FILE")" == "seed" ]] \
        || fail "$PRIV_NAME removal went through a linked saved-games folder"
    grep -q 'delete it by hand' <<< "$out" || fail "no hint for $PRIV_NAME behind a link"
    rm -f "$LINKED" "$HOME_DIR/.config/systemd/user/scuffed-stat-tracker.service.d/data-dir.conf"
done
pass "private folders outside home or behind a link are left, with a hint"

# ── more cases, each with its own home folder ────────────────────────────────

CASE_CTL="$TMP/bin/systemctl-case"
cat > "$CASE_CTL" << EOF
#!/bin/sh
printf '%s\n' "\$*" >> "$LOG"
EOF
chmod +x "$CASE_CTL"
CASE_N=0
# A fresh install in a fresh home. Sets CHOME, CPREFIX, CDATA and CSETTINGS.
new_case() {
    CASE_N=$((CASE_N + 1))
    CHOME="$TMP/case-$CASE_N"
    CPREFIX="$CHOME/.local"
    CDATA="$CHOME/.local/share/scuffed-stat-tracker"
    CSETTINGS="$CHOME/.config/scuffed-stat-tracker"
    mkdir -p "$CHOME"
    run_install "$CHOME" "$CPREFIX" 2>/dev/null
    mkdir -p "$CDATA/stats.surrealkv" "$CSETTINGS"
    printf 'games\n' > "$CDATA/stats.surrealkv/db"
}
# Run uninstall.sh in the case. Extra NAME=value words go before `--`.
# Sets CODE and leaves the messages in $TMP/case.err.
run_case() {
    local -a vars=()
    while [[ "$1" != -- ]]; do
        vars+=("$1")
        shift
    done
    shift
    : > "$LOG"
    CODE=0
    env HOME="$CHOME" PREFIX="$CPREFIX" SCUFFED_SYSTEMCTL="$CASE_CTL" "${vars[@]}" \
        bash "$UNINSTALL" "$@" >/dev/null 2>"$TMP/case.err" < /dev/null || CODE=$?
}
said() { grep -qF -- "$1" "$TMP/case.err"; }
case_fail() { fail "$1. messages: $(cat "$TMP/case.err")"; }

# config.toml names the saved-games folder when there is no drop-in, and
# wins over an old one.
for quoted in '"%s"' "'%s' # games" '"%s/"'; do
    new_case
    GAMES="$CHOME/my games"
    mkdir -p "$GAMES/stats.surrealkv" "$GAMES/private/own-name"
    printf 'games\n' > "$GAMES/stats.surrealkv/db"
    # shellcheck disable=SC2059 # the quoting is what this loop changes
    printf "# mine\ndata_dir = $quoted\n[sync]\ntoken = \"secret\"\n" "$GAMES" \
        > "$CSETTINGS/config.toml"
    write_dropin "$CHOME" "$CHOME/old-games"
    run_case -- --purge --yes
    [[ $CODE -eq 0 ]] || case_fail "purge of a data_dir from config.toml exited $CODE"
    [[ ! -e "$GAMES" ]] || case_fail "purge missed data_dir from config.toml ($quoted)"
    [[ -e "$CDATA/stats.surrealkv/db" ]] || case_fail "purge took the default folder instead"
    said "Deleted the tracker's saved games in $GAMES." || case_fail "the deleted folder was not named"
    [[ ! -e "$CSETTINGS" ]] || case_fail "the settings were left"
done
pass "purge reads data_dir from config.toml and names the folder"

# A data_dir this script cannot read: say so, and keep games and settings.
new_case
printf 'data_dir = "/games/\\u00e5"\n' > "$CSETTINGS/config.toml"
run_case -- --purge --yes
[[ $CODE -ne 0 ]] || case_fail "an unreadable data_dir exited 0"
said "data_dir in $CSETTINGS/config.toml could not be read" || case_fail "unreadable data_dir not named"
[[ -f "$CDATA/stats.surrealkv/db" && -f "$CSETTINGS/config.toml" ]] \
    || case_fail "something was deleted with an unreadable data_dir"
[[ ! -e "$CPREFIX/bin/stat-tracker-gui" ]] || case_fail "the program was left"

# Nothing is reported as deleted when the folder is not there, or outside home.
new_case
printf 'data_dir = "%s/gone"\n' "$CHOME" > "$CSETTINGS/config.toml"
run_case -- --purge --yes
if said "Deleted the tracker's saved games"; then
    case_fail "a missing folder was reported as deleted"
fi
new_case
mkdir -p "$TMP/other-disk/stats.surrealkv"
printf 'data_dir = "%s/other-disk"\n' "$TMP" > "$CSETTINGS/config.toml"
run_case -- --purge --yes
[[ -d "$TMP/other-disk/stats.surrealkv" ]] || case_fail "games outside home were deleted"
if said "Deleted the tracker's saved games" || ! said "Kept the saved games in $TMP/other-disk"; then
    case_fail "games outside home were not reported as kept"
fi
pass "purge only reports what it deleted"

# A linked systemd folder (dotfile managers) is named, and the rest goes.
new_case
mkdir -p "$CDATA/private/own-name" "$CHOME/dotfiles"
printf 'token = "secret"\n' > "$CSETTINGS/config.toml"
mv "$CHOME/.config/systemd/user" "$CHOME/dotfiles/user"
ln -s "$CHOME/dotfiles/user" "$CHOME/.config/systemd/user"
UNIT_FILE="$CHOME/.config/systemd/user/scuffed-stat-tracker.service"
run_case -- --yes
[[ $CODE -ne 0 ]] || case_fail "a linked systemd folder exited 0"
said "Still there: " && said "$UNIT_FILE" || case_fail "the linked unit was not named"
[[ -f "$CHOME/dotfiles/user/scuffed-stat-tracker.service" ]] || case_fail "a link was followed"
[[ ! -e "$CPREFIX/bin/stat-tracker-gui" && ! -e "$CPREFIX/lib/scuffed-stat-tracker" ]] \
    || case_fail "a linked systemd folder left the program"
[[ ! -e "$CDATA/private" ]] || case_fail "a linked systemd folder left the private pictures"
[[ -f "$CSETTINGS/config.toml" ]] || case_fail "keep-data removed the settings"
run_install "$CHOME" "$CPREFIX" 2>/dev/null
run_case -- --purge --yes
[[ $CODE -ne 0 && ! -e "$CDATA" && ! -e "$CSETTINGS" ]] \
    || case_fail "a linked systemd folder stopped the purge"
pass "a linked systemd folder does not stop the uninstall"

# A shared saved-games folder keeps other people's debug, shadow, commands,
# portraits and tessdata.
new_case
GAMES="$CHOME/Games"
mkdir -p "$GAMES"/{stats.surrealkv,debug/rejected,shadow,commands,portraits,tessdata}
printf 'data_dir = "%s"\n' "$GAMES" > "$CSETTINGS/config.toml"
ours=(debug/rejected/x.png debug/row_3.png shadow/digits.jsonl
    commands/cmd_1_2.json portraits/.seed-geometry)
theirs=(debug/run.sh shadow/map.txt commands/list.txt portraits/family.png
    tessdata/eng.traineddata)
for name in "${ours[@]}" "${theirs[@]}"; do
    printf 'x\n' > "$GAMES/$name"
done
run_case -- --purge --yes
[[ $CODE -eq 0 ]] || case_fail "purge of a shared folder exited $CODE"
for name in "${ours[@]}"; do
    [[ ! -e "$GAMES/$name" ]] || case_fail "purge left $name"
done
for name in "${theirs[@]}"; do
    [[ -e "$GAMES/$name" ]] || case_fail "purge deleted $name, which is not the tracker's"
done
said "Kept $GAMES/portraits" || case_fail "the kept folder was not named"
# In the tracker's own folder they go whole.
new_case
mkdir -p "$CDATA/debug" "$CDATA/portraits"
printf 'x\n' > "$CDATA/debug/from-an-older-version.png"
printf 'x\n' > "$CDATA/portraits/ana.png"
run_case -- --purge --yes
[[ ! -e "$CDATA" ]] || case_fail "purge left files in the tracker's own folder"
pass "purge leaves other files in debug, shadow, commands, portraits and tessdata"

# XDG_CONFIG_HOME: config.toml is there, session.env in ~/.config.
new_case
mkdir -p "$CHOME/conf/scuffed-stat-tracker" "$CHOME/xdg-games/stats.surrealkv"
printf 'data_dir = "%s/xdg-games"\n[sync]\ntoken = "secret"\n' "$CHOME" \
    > "$CHOME/conf/scuffed-stat-tracker/config.toml"
printf 'DISPLAY=:0\n' > "$CSETTINGS/session.env"
run_case XDG_CONFIG_HOME="$CHOME/conf" -- --purge --yes
[[ $CODE -eq 0 ]] || case_fail "purge with XDG_CONFIG_HOME exited $CODE"
[[ ! -e "$CHOME/conf/scuffed-stat-tracker" ]] || case_fail "purge left the sync token in XDG_CONFIG_HOME"
[[ ! -e "$CSETTINGS" ]] || case_fail "purge left ~/.config/scuffed-stat-tracker"
[[ ! -e "$CHOME/xdg-games" ]] || case_fail "purge missed data_dir in XDG_CONFIG_HOME"
# A linked config.toml, or one outside home, stays and is named.
new_case
mkdir -p "$TMP/far/scuffed-stat-tracker" "$CHOME/dotfiles"
printf 'token = "far"\n' > "$TMP/far/scuffed-stat-tracker/config.toml"
printf 'token = "secret"\n' > "$CHOME/dotfiles/config.toml"
rm -f "$CSETTINGS/config.toml"
ln -s "$CHOME/dotfiles/config.toml" "$CSETTINGS/config.toml"
run_case XDG_CONFIG_HOME="$TMP/far" -- --purge --yes
[[ $CODE -ne 0 && -f "$CHOME/dotfiles/config.toml" && -f "$TMP/far/scuffed-stat-tracker/config.toml" ]] \
    || case_fail "settings behind a link or outside home were not kept with an error"
said "$CSETTINGS/config.toml" && said "$TMP/far/scuffed-stat-tracker/config.toml" \
    || case_fail "a sync token that stays was not named"
pass "purge finds the settings with XDG_CONFIG_HOME, and names a token it leaves"

# XDG_DATA_HOME moves the default folder. The installer still puts the
# reading models in ~/.local/share.
new_case
rm -rf "$CDATA/stats.surrealkv"
XGAMES="$CHOME/xdata/scuffed-stat-tracker"
mkdir -p "$CDATA/tessdata" "$XGAMES/stats.surrealkv" "$XGAMES/private/own-name"
printf 'model\n' > "$CDATA/tessdata/eng.traineddata"
run_case XDG_DATA_HOME="$CHOME/xdata" -- --purge --yes
[[ $CODE -eq 0 && ! -e "$XGAMES" && ! -e "$CDATA" ]] || case_fail "purge missed XDG_DATA_HOME"
said "Deleted the tracker's saved games in $XGAMES." || case_fail "the XDG_DATA_HOME folder was not named"
if said "Deleted the tracker's saved games in $CDATA."; then
    case_fail "reading models were reported as saved games"
fi

# Two settings folders, each with its own saved games.
# Usage: two_settings  (after new_case; A is in conf, B in ~/.config)
two_settings() {
    mkdir -p "$CHOME/conf/scuffed-stat-tracker" "$CHOME/A/stats.surrealkv" "$CHOME/B/stats.surrealkv"
    printf 'data_dir = "%s/A"\n' "$CHOME" > "$CHOME/conf/scuffed-stat-tracker/config.toml"
    printf 'data_dir = "%s/B"\n' "$CHOME" > "$CSETTINGS/config.toml"
}
new_case
two_settings
run_case XDG_CONFIG_HOME="$CHOME/conf" -- --purge --yes
[[ $CODE -eq 0 && ! -e "$CHOME/A" && ! -e "$CHOME/B" ]] || case_fail "purge missed one of two data_dirs"
said "saved games in $CHOME/A." && said "saved games in $CHOME/B." \
    || case_fail "one of two deleted folders was not named"
[[ -f "$CDATA/stats.surrealkv/db" ]] || case_fail "purge took games the settings do not name"
said "Kept the saved games in $CDATA" || case_fail "saved games that stay were not named"
new_case
two_settings
printf 'data_dir = "/games/\\u00e5"\n' > "$CSETTINGS/config.toml"
run_case XDG_CONFIG_HOME="$CHOME/conf" -- --purge --yes
[[ $CODE -ne 0 && -d "$CHOME/A/stats.surrealkv" && -f "$CHOME/conf/scuffed-stat-tracker/config.toml" ]] \
    || case_fail "one unreadable data_dir of two did not keep games and settings"
pass "purge finds every saved-games folder, and names the ones that stay"

# A tracker the app started: only daemon.pid knows it.
# Usage: fake_tracker PROGRAM START_TICKS  (as process 4242 in $TMP/proc)
fake_tracker() {
    rm -rf "$TMP/proc"
    mkdir -p "$TMP/proc/4242"
    ln -s "$1" "$TMP/proc/4242/exe"
    printf '4242 (scuffed (x) tr) S 1 1 1 0 -1 0 0 0 0 0 0 0 0 0 20 0 1 0 %s 1 2\n' "$2" \
        > "$TMP/proc/4242/stat"
}
NO_BUS="$TMP/bin/systemctl-no-bus"
cat > "$NO_BUS" << 'EOF'
#!/bin/sh
echo 'Failed to connect to bus: No medium found' >&2
exit 1
EOF
chmod +x "$NO_BUS"
for ctl in "$NO_BUS" "$TMP/no-such-systemctl"; do
    new_case
    printf '4242\n999\n' > "$CDATA/daemon.pid"
    fake_tracker "$CPREFIX/bin/scuffed-stat-tracker (deleted)" 999
    run_case SCUFFED_SYSTEMCTL="$ctl" SCUFFED_PROC_ROOT="$TMP/proc" -- --purge --yes
    [[ $CODE -ne 0 ]] || case_fail "a live tracker did not stop the uninstall ($ctl)"
    said "still running" || case_fail "still-running message missing ($ctl)"
    [[ -x "$CPREFIX/bin/stat-tracker-gui" && -f "$CDATA/stats.surrealkv/db" ]] \
        || case_fail "files were deleted under a running tracker ($ctl)"
    # The same process id, but not that tracker any more.
    fake_tracker "$CPREFIX/bin/scuffed-stat-tracker" 1000
    run_case SCUFFED_SYSTEMCTL="$ctl" SCUFFED_PROC_ROOT="$TMP/proc" -- --yes
    [[ $CODE -eq 0 && ! -e "$CPREFIX/bin/stat-tracker-gui" ]] \
        || case_fail "a stale daemon.pid blocked the uninstall ($ctl)"
done
# In the XDG_DATA_HOME folder, and in the second of two settings folders.
new_case
two_settings
fake_tracker "$CPREFIX/bin/scuffed-stat-tracker" 999
mkdir -p "$CHOME/xdata/scuffed-stat-tracker"
for pid_dir in "$CHOME/xdata/scuffed-stat-tracker" "$CHOME/B"; do
    printf '4242\n999\n' > "$pid_dir/daemon.pid"
    run_case SCUFFED_SYSTEMCTL="$NO_BUS" SCUFFED_PROC_ROOT="$TMP/proc" \
        XDG_DATA_HOME="$CHOME/xdata" XDG_CONFIG_HOME="$CHOME/conf" -- --purge --yes
    [[ $CODE -ne 0 && -x "$CPREFIX/bin/stat-tracker-gui" && -d "$CHOME/A" ]] \
        || case_fail "a live tracker in $pid_dir did not stop the uninstall"
    rm -f "$pid_dir/daemon.pid"
done
new_case
printf '4242\n' > "$CDATA/daemon.pid"
fake_tracker /usr/bin/scuffed-station 999
run_case SCUFFED_PROC_ROOT="$TMP/proc" -- --yes
[[ $CODE -eq 0 ]] || case_fail "another program with the old process id blocked the uninstall"
pass "a tracker the app started blocks the uninstall, with and without systemd"

# A second install in another prefix, which never took over the service.
new_case
mkdir -p "$CDATA/private/own-name" "$CDATA/tessdata"
printf 'model\n' > "$CDATA/tessdata/eng.traineddata"
MAIN_PREFIX="$CPREFIX"
CPREFIX="$CHOME/second"
env HOME="$CHOME" PREFIX="$CPREFIX" SKIP_INTEGRATION=1 bash "$PKG/install.sh" 2>/dev/null
SECOND_MANIFEST="$CPREFIX/share/scuffed-stat-tracker/install-manifest.txt"
# What a full second install records, after the first one was updated.
{
    printf '%s\n' "$CHOME/.config/systemd/user/scuffed-stat-tracker.service"
    printf '%s\n' "$CHOME/.local/share/applications/scuffed-stat-tracker.desktop"
    printf '%s\n' "$CDATA/tessdata/eng.traineddata"
} >> "$SECOND_MANIFEST"
printf '4242\n' > "$CDATA/daemon.pid"
fake_tracker "$MAIN_PREFIX/bin/scuffed-stat-tracker" 999
run_case SCUFFED_PROC_ROOT="$TMP/proc" -- --yes
[[ $CODE -eq 0 ]] || case_fail "removing a second install exited $CODE"
[[ ! -e "$CPREFIX/bin/stat-tracker-gui" ]] || case_fail "the second install was left"
if grep -q disable "$LOG"; then
    case_fail "removing a second install switched off the main one"
fi
for path in "$MAIN_PREFIX/bin/scuffed-stat-tracker" "$CDATA/private/own-name" \
    "$CDATA/tessdata/eng.traineddata" "$CHOME/.config/systemd/user/scuffed-stat-tracker.service" \
    "$CHOME/.local/share/applications/scuffed-stat-tracker.desktop"; do
    [[ -e "$path" ]] || case_fail "removing a second install deleted $path"
done
said "Another install of the tracker is on this computer: $MAIN_PREFIX/bin/scuffed-stat-tracker" \
    || case_fail "the main install was not named"

# A home install next to a system package: install.sh and uninstall.sh say so.
new_case
mkdir -p "$TMP/pkg-units" "$TMP/pkg-root/bin"
printf 'package\n' > "$TMP/pkg-root/bin/scuffed-stat-tracker"
printf '[Service]\nExecStart=%s/pkg-root/bin/scuffed-stat-tracker\n' "$TMP" \
    > "$TMP/pkg-units/scuffed-stat-tracker.service"
SCUFFED_SYSTEM_UNIT_DIRS="$TMP/pkg-units" run_install "$CHOME" "$CPREFIX" 2>"$TMP/case.err"
said "Another install of the tracker is on this computer: $TMP/pkg-root/bin/scuffed-stat-tracker" \
    || case_fail "install.sh did not warn about the package"
run_case SCUFFED_SYSTEM_UNIT_DIRS="$TMP/pkg-units" -- --yes
[[ $CODE -eq 0 ]] || case_fail "removing the home install exited $CODE"
grep -q 'disable --now scuffed-stat-tracker.service' "$LOG" \
    || case_fail "the home install's own service was not switched off"
said "systemctl --user enable --now" || case_fail "no hint how to start the package's service"
run_install "$CHOME" "$CPREFIX" 2>"$TMP/case.err"
if said "Another install"; then
    case_fail "install.sh warned about itself"
fi
pass "a second install leaves the main one working, and both scripts name it"

# install.sh and bootstrap.sh ignore SIGPIPE, so a lookup that stopped
# reading at its match would leave the list writer on a closed pipe and
# print "write error: Broken pipe". The writer here sends the match first,
# waits, then writes the rest; every write must still land.
DRAIN_OK="$TMP/drain-ok"
rm -f "$DRAIN_OK"
set +e
drain_err="$(
    bash -c '
        trap "" PIPE
        source "$1"
        drain_ok="$2"
        expanded_install_paths() {
            printf "%s\n" "bin always /p/bin/scuffed-stat-tracker"
            sleep 0.3
            local i
            for ((i = 0; i < 20; i++)); do
                printf "%s\n" "data purge /h/.local/share/x$i" || exit 1
            done
            : > "$drain_ok"
        }
        install_path_named /h /p bin scuffed-stat-tracker
    ' _ "$PATHS" "$DRAIN_OK" 2>&1
)"
set -e
[[ "$drain_err" == "/p/bin/scuffed-stat-tracker" ]] \
    || fail "lookup printed more than the path: $drain_err"
[[ -f "$DRAIN_OK" ]] || fail "lookup stopped reading at its match"
pass "path lookup reads the whole list (no broken pipe with SIGPIPE ignored)"

echo "all uninstall path checks passed"
