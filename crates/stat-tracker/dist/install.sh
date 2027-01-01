#!/usr/bin/env bash
# In-tarball installer for prebuilt Linux releases (no Rust/cargo).
#
# Expected layout (release asset root after extract):
#   bin/scuffed-stat-tracker
#   bin/stat-tracker-gui   (Iced UI from scuffed-stat-tracker-ui)
#   lib/scuffed-stat-tracker/ocr/*  (daemon OCR closure; RPATH …/ocr)
#   lib/scuffed-stat-tracker/gui/*  (GUI libxdo; RPATH …/gui)
#   (v0.4.0 used a flat lib/* on $ORIGIN/../lib - that shadowed system OpenSSL)
#   tessdata/eng.traineddata        (optional - runtime OCR model, since v0.3.0)
#   tessdata/koverwatch.traineddata (optional - CI-trained game-font model, since v0.3.0)
#   assets/scuffed-stat-tracker.desktop
#   assets/scuffed-stat-tracker.service
#   assets/scuffed-stat-tracker-session.service
#   share/licenses/scuffed-stat-tracker/  (third-party license texts)
#   import-session-env.sh   (reads compositor environ; installed under PREFIX)
#   systemd-unit.sh         (sourced; rewrites ExecStart to $PREFIX/bin)
#   install-paths.sh        (sourced; the only list of install paths)
#   install.sh   (this file)
#   VERSION      (optional)
#
# Usage (from extracted tree):
#   ./install.sh
#   PREFIX=$HOME/.local ./install.sh
set -euo pipefail
# The in-app updater runs bootstrap.sh, and so this script, on pipes. If the
# app exits mid-install (tray Quit), a write to its closed pipe must not kill
# the install, so SIGPIPE is ignored and every log write ignores a failure.
trap '' PIPE

PKG_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
# shellcheck source=install-paths.sh
source "$PKG_ROOT/install-paths.sh"
PREFIX="${PREFIX:-$HOME/.local}"
ASSETS_DIR="$PKG_ROOT/assets"
DAEMON_BIN="$PKG_ROOT/bin/scuffed-stat-tracker"
GUI_BIN="$PKG_ROOT/bin/stat-tracker-gui"
UNIT="scuffed-stat-tracker.service"
DESKTOP="scuffed-stat-tracker.desktop"

RED='\033[0;31m'
YLW='\033[1;33m'
GRN='\033[0;32m'
NC='\033[0m'

# All logging goes to stderr; stdout is reserved for any machine-parseable
# output. Mirrors the bootstrap.sh fix (3cd2c0c): a log line on stdout there
# shifted a mapfile parse and broke the release fetch. error() was already on
# stderr - info()/warn() now match it. A failed write (stderr closed by an
# app that quit) is not fatal.
info()  { echo -e "${GRN}[install]${NC} $*" >&2 || true; }
warn()  { echo -e "${YLW}[ warn ]${NC} $*" >&2 || true; }
error() { echo -e "${RED}[error ]${NC} $*" >&2 || true; }

# Sonames the dynamic loader cannot resolve, one per line.
# ldd prints "libssl.so.3 => not found": the soname is the first field.
# A resolved line ("libc.so.6 => /usr/lib/libc.so.6") is not missing, so
# this does not name a library that is present and does not print "not".
# When ldd cannot say (it is missing, or the file is not a dynamic
# executable), the loader line is used instead:
# "error while loading shared libraries: libssl.so.3: cannot open ...".
# LD_LIBRARY_PATH and LD_PRELOAD are cleared so a library the unit will
# not have cannot hide a miss.
missing_sonames() {
    local bin="$1" loader_err="$2"
    local line soname
    local -a names=()
    if command -v ldd >/dev/null 2>&1; then
        while IFS= read -r line; do
            [[ -n "$line" ]] && names+=("$line")
        done < <(env -u LD_LIBRARY_PATH -u LD_PRELOAD ldd "$bin" 2>/dev/null | awk '
            $2 == "=>" && $3 == "not" && $4 == "found" && $1 ~ /^lib.+\.so/ { print $1 }
        ' || true)
    fi
    if [[ ${#names[@]} -eq 0 && -n "$loader_err" ]]; then
        soname="$(printf '%s\n' "$loader_err" | sed -n 's/.*error while loading shared libraries: \([^:]*\):.*/\1/p' || true)"
        soname="${soname%%$'\n'*}"
        if [[ "$soname" == lib*.so* ]]; then
            names+=("$soname")
        fi
    fi
    if [[ ${#names[@]} -gt 0 ]]; then
        printf '%s\n' "${names[@]}"
    fi
}

# --version, with the loader environment the unit will have. Combined
# stdout and stderr are printed. No temp file: mktemp follows TMPDIR, and
# a missing TMPDIR must not turn a working binary into a failed check.
# `timeout` caps a hang. A value that is not a positive number of seconds
# is ignored, so a bad SCUFFED_SMOKE_TIMEOUT cannot refuse a working build.
# -k 5 sends KILL if the binary ignores the first signal.
smoke_timeout_secs() {
    local raw="${SCUFFED_SMOKE_TIMEOUT:-30}"
    if [[ "$raw" =~ ^[1-9][0-9]*$ ]]; then
        printf '%s' "$raw"
    else
        printf '30'
    fi
}
run_smoke_version() {
    local bin="$1" limit
    limit="$(smoke_timeout_secs)"
    if command -v timeout >/dev/null 2>&1; then
        timeout -k 5 --foreground "$limit" env -u LD_LIBRARY_PATH -u LD_PRELOAD "$bin" --version 2>&1
    else
        env -u LD_LIBRARY_PATH -u LD_PRELOAD "$bin" --version 2>&1
    fi
}

# Failure text. A named missing soname is the last line, because the
# in-app updater shows only that line, and only that case asks for a
# library. Any other status (the file cannot be executed, a hang, a
# crash, a symbol version) says the binary could not be started and
# gives the status. Loader text is printed with printf, not echo -e.
report_load_failure() {
    local bin="$1" err="$2" headline="$3" status="$4"
    local line
    local -a missing=()
    error "$headline"
    while IFS= read -r line; do
        [[ -n "$line" ]] && missing+=("$line")
    done < <(missing_sonames "$bin" "$err")
    # 125 and 126 are handled before this function. A status that reaches
    # here with a named soname is a library the player can install.
    if [[ ${#missing[@]} -gt 0 ]]; then
        error "Install the package that provides ${missing[*]}, then run the update again."
        error "Missing libraries: ${missing[*]}"
        return 0
    fi
    error "The binary could not be started (status $status)."
    if [[ -n "$err" ]]; then
        printf '%s\n' "$err" >&2 || true
    else
        error "The binary printed nothing."
    fi
}

# Run `bin --version`. On success print "$label binary runs (...)".
# On failure print "$headline" and the missing sonames, and return 1.
# Does not set SMOKE_OK: the caller does that only after the installed
# copy has loaded, which is what a later restart is allowed to start.
smoke_check_one() {
    local bin="$1" label="$2" headline="$3"
    local out status
    out="$(run_smoke_version "$bin")" && status=0 || status=$?
    if [[ "$status" -eq 0 ]]; then
        info "$label binary runs ($out)"
        return 0
    fi
    # 124 is timeout's own status. 137 is timeout -k sending KILL when the
    # binary ignores the first signal. Both are the time cap.
    if [[ "$status" -eq 124 || "$status" -eq 137 ]]; then
        error "$headline"
        error "The binary could not be started (status $status)."
        error "The load check timed out after $(smoke_timeout_secs)s."
        return 1
    fi
    if [[ "$status" -eq 125 || "$status" -eq 126 || "$status" -ge 128 ]]; then
        error "$headline"
        error "The binary could not be started (status $status)."
        if [[ -n "$out" ]]; then
            printf '%s\n' "$out" >&2 || true
        fi
        return 1
    fi
    report_load_failure "$bin" "$out" "$headline" "$status"
    return 1
}

# Destinations come from install-paths.sh so uninstall cannot drift.
# The overrides have a SCUFFED_ prefix: build shells often export a plain
# BIN_DIR or LIB_DIR, and the in-app updater hands its environment on.
_path_or_die() {
    install_path_named "$HOME" "$PREFIX" "$1" "$2" || {
        error "install path list has no $1 $2"
        exit 1
    }
}
BIN_DIR="${SCUFFED_BIN_DIR:-$(dirname "$(_path_or_die bin scuffed-stat-tracker)")}"
LIB_DIR="${SCUFFED_LIB_DIR:-$(dirname "$(_path_or_die libdir scuffed-stat-tracker)")}"
DESKTOP_DIR="${SCUFFED_DESKTOP_DIR:-$(dirname "$(_path_or_die desktop scuffed-stat-tracker.desktop)")}"
SYSTEMD_DIR="${SCUFFED_SYSTEMD_DIR:-$(dirname "$(_path_or_die unit scuffed-stat-tracker.service)")}"
MANIFEST="$(_path_or_die manifest install-manifest.txt)"
MANIFEST_DIR="$(dirname "$MANIFEST")"
DATA_ROOT="$(_path_or_die data scuffed-stat-tracker)"
LIST_DEST="$(_path_or_die list install-paths.sh)"

# ~/.local/bin can be a link to another folder. The loader looks for the
# bundled libs at $ORIGIN/../lib from the real folder, and the uninstaller
# looks for install-paths.sh there too, so install into the real folder and
# the lib folder next to it.
# The app takes its install folder from the real path, the terminal tools use
# PREFIX. MANIFEST_TWIN is the manifest the other one reads: both files get
# the same lines, so either can remove everything.
BIN_LINK="$BIN_DIR"
MANIFEST_TWIN=""
if [[ -L "$BIN_DIR" ]]; then
    if ! BIN_DIR="$(cd -P -- "$BIN_LINK" 2>/dev/null && pwd)"; then
        error "$BIN_LINK is a link to a folder that cannot be opened. Create that folder or remove the link, then run this again."
        exit 1
    fi
    REAL_PREFIX="${BIN_DIR%/*}"
    if mkdir -p -- "$REAL_PREFIX/lib" 2>/dev/null && [[ -w "$REAL_PREFIX/lib" ]]; then
        LIB_DIR="${SCUFFED_LIB_DIR:-$REAL_PREFIX/lib}"
        LIST_DEST="$REAL_PREFIX/lib/scuffed-stat-tracker/install-paths.sh"
    else
        # Still fine when the system has the libraries. The load check on the
        # installed copy decides.
        warn "Cannot write to $REAL_PREFIX/lib, where the tracker looks for its own libraries. It has to use the system's."
    fi
    if [[ "${BIN_DIR##*/}" == bin ]]; then
        MANIFEST_TWIN="$(install_path_named "$HOME" "$REAL_PREFIX" manifest install-manifest.txt)"
    fi
    info "$BIN_LINK is a link: installing into $BIN_DIR and $LIB_DIR"
elif [[ -L "$HOME/.local/bin" && "$HOME/.local/bin" -ef "$BIN_DIR" ]]; then
    # An update from the app: PREFIX is already the real folder.
    BIN_LINK="$HOME/.local/bin"
    MANIFEST_TWIN="$(install_path_named "$HOME" "$HOME/.local" manifest install-manifest.txt)"
fi

# >>> atomic_install
# Write to a temp file in the destination directory, then rename over the
# target. rename(2) replaces the directory entry, so a crash mid-copy leaves
# the previous binary intact (no truncated ELF at the live path).
# ATOMIC_TMP names the last temp file, for `finish` after a signal.
atomic_install() {
    local src="$1" dest="$2" mode="${3:-755}"
    local dir base tmp
    if [[ ! -f "$src" ]]; then
        error "atomic_install: not a regular file: $src"
        return 1
    fi
    dir="$(dirname -- "$dest")"
    base="$(basename -- "$dest")"
    mkdir -p -- "$dir"
    tmp="$(mktemp "$dir/.${base}.XXXXXX")"
    ATOMIC_TMP="$tmp"
    if ! cp -f -- "$src" "$tmp"; then
        rm -f -- "$tmp"
        return 1
    fi
    if ! chmod "$mode" "$tmp"; then
        rm -f -- "$tmp"
        return 1
    fi
    if ! mv -f -- "$tmp" "$dest"; then
        rm -f -- "$tmp"
        return 1
    fi
}
# <<< atomic_install

# Quote a path for Desktop Entry Exec/TryExec (Freedesktop reserved chars).
desktop_exec_value() {
    local p="$1"
    case "$p" in
        *[[:space:]\"\'\\\<\>~\|\&\;\$\*\?\#\(\)\`]*)
            p="${p//\\/\\\\}"
            p="${p//\"/\\\"}"
            printf '"%s"' "$p"
            ;;
        *)
            printf '%s' "$p"
            ;;
    esac
}

# Resolve BIN_DIR/stat-tracker-gui to an absolute path. App launchers
# (AerynOS / Cosmic / GNOME) often omit ~/.local/bin from session PATH,
# so a bare Exec=stat-tracker-gui works from a terminal but not the menu.
absolute_gui_bin() {
    local gui="$BIN_DIR/stat-tracker-gui"
    if [[ "$gui" != /* ]]; then
        gui="$(cd "$(dirname "$gui")" && pwd)/stat-tracker-gui"
    fi
    printf '%s' "$gui"
}

write_desktop_entry() {
    local src="$1" dest="$2" gui_bin="$3"
    local exec_val
    exec_val="$(desktop_exec_value "$gui_bin")"
    mkdir -p "$(dirname "$dest")"
    {
        while IFS= read -r line || [[ -n "$line" ]]; do
            case "$line" in
                Exec=*)    printf 'Exec=%s\n' "$exec_val" ;;
                TryExec=*) printf 'TryExec=%s\n' "$exec_val" ;;
                *)         printf '%s\n' "$line" ;;
            esac
        done < "$src"
    } > "$dest"
    chmod 644 "$dest"
}

refresh_desktop_database() {
    local dir="$1"
    if command -v update-desktop-database &>/dev/null; then
        update-desktop-database "$dir" 2>/dev/null || true
        info "Refreshed desktop database → $dir"
    else
        warn "update-desktop-database not found (desktop-file-utils)."
        warn "If the app launcher does not show Scuffed Stat Tracker, run:"
        warn "    update-desktop-database $dir"
        warn "then log out/in. gtk-update-icon-cache is not needed (theme Icon)."
    fi
}

# SKIP_INTEGRATION=<non-empty> installs binaries/libs only and skips the
# desktop entry + systemd user unit - so throwaway-PREFIX installs (clean-room
# tests, bootstrap smoke) don't pollute the real $HOME. Unset/empty = full
# install (default, unchanged). bootstrap.sh passes this through.
SKIP_INTEGRATION="${SKIP_INTEGRATION:-}"
INSTALLED_UNITS=0
# Set to 1 only after the installed daemon actually runs. Stays 0 when the
# smoke check fails, so a later restart cannot proceed on a bad binary.
SMOKE_OK=0

# Every file this script installs is recorded here and written to
# $PREFIX/share/scuffed-stat-tracker/install-manifest.txt so uninstall.sh can
# remove exactly what we put on disk (the bundled libs land in a shared
# $PREFIX/lib/scuffed-stat-tracker/{ocr,gui} and are unidentifiable without it).
MANIFEST_ENTRIES=()
# Paths removed during a v0.4.0 → 0.4.1 upgrade (flat $PREFIX/lib leftovers).
REMOVED_ENTRIES=()

# ── Layout checks ─────────────────────────────────────────────────────────────

if [[ ! -x "$DAEMON_BIN" && ! -f "$DAEMON_BIN" ]]; then
    error "missing prebuilt daemon: $DAEMON_BIN"
    error "This installer is for release tarballs. From a source checkout use crates/stat-tracker/install.sh instead."
    exit 1
fi
if [[ ! -f "$GUI_BIN" ]]; then
    error "missing prebuilt GUI: $GUI_BIN"
    exit 1
fi
if [[ ! -f "$ASSETS_DIR/$DESKTOP" ]]; then
    error "missing desktop entry: $ASSETS_DIR/$DESKTOP"
    exit 1
fi
if [[ ! -f "$ASSETS_DIR/$UNIT" ]]; then
    error "missing systemd unit: $ASSETS_DIR/$UNIT"
    exit 1
fi

if [[ -f "$PKG_ROOT/VERSION" ]]; then
    info "Installing version $(tr -d '\n' <"$PKG_ROOT/VERSION")"
fi

# ── Platform / runtime hints ──────────────────────────────────────────────────

case "$(uname -s)" in
    Linux) ;;
    *)
        error "Prebuilt releases are Linux-only (got $(uname -s))."
        exit 1
        ;;
esac

arch="$(uname -m)"
if [[ "$arch" != "x86_64" && "$arch" != "amd64" ]]; then
    warn "Release binaries are built for x86_64; this machine is $arch, so they may not run."
fi

if ! groups 2>/dev/null | grep -qw input; then
    warn "You are not in the 'input' group."
    warn "The daemon reads keyboard events (Tab) from /dev/input, and the"
    warn "companion shortcut does the same. Add your user to the group:"
    warn "    sudo usermod -aG input \$USER"
    warn "Then log out of the desktop session and log back in."
    warn "A new terminal is not enough: open sessions keep the old groups."
    warn "Continuing anyway. You can fix this later."
    echo >&2 || true
fi

# eng.traineddata locations across distros (daemon probes these at runtime too).
# The release tarball ships tessdata/ next to this installer. That copy is
# installed a few lines below, so it counts before any system path. Otherwise
# a machine without a distro model warns, then the bundled file is copied.
# TESSDATA_SYSTEM_ROOT (empty by default) is put in front of the system
# paths, so a test can run this on a machine that has the model installed.
find_eng_traineddata() {
    local sys="${TESSDATA_SYSTEM_ROOT:-}"
    local candidates=(
        "$PKG_ROOT/tessdata/eng.traineddata"
        "${TESSDATA_PREFIX:-}/eng.traineddata"
        "${TESSDATA_PREFIX:-}/tessdata/eng.traineddata"
        "$sys/usr/share/tessdata/eng.traineddata"
        "$sys/usr/local/share/tessdata/eng.traineddata"
        "$sys/usr/share/tesseract/tessdata/eng.traineddata"
    )
    local d
    for d in "$sys"/usr/share/tesseract-ocr/*/tessdata; do
        candidates+=("${d}/eng.traineddata")
    done
    local f
    for f in "${candidates[@]}"; do
        [[ -n "$f" && -f "$f" ]] && return 0
    done
    return 1
}

# Only classic OCR needs eng.traineddata. The check always runs: with
# `ocr = "off"` in config.toml the tracker may still keep classic OCR on (a
# tracker version that cannot turn it off yet, or a missing reader pack), and
# the member may turn it back on. Asked off, a missing model is a note, not a
# warning, and it still says what to install.
if find_eng_traineddata; then
    :
elif config_ocr_is_off "$HOME"; then
    info "eng.traineddata not found. config.toml asks for classic OCR off, so the tracker may not need it."
    info "It does need it whenever it keeps classic OCR on: a tracker version that cannot turn it off yet, a missing reader pack, or you turn classic OCR back on."
    info "  Arch:    sudo pacman -S tesseract-data-eng"
    info "  Debian:  sudo apt install tesseract-ocr-eng"
    info "  Fedora:  sudo dnf install tesseract-langpack-eng"
else
    warn "eng.traineddata not found. Install your distro's eng tessdata package."
    warn "  Arch:    sudo pacman -S tesseract-data-eng"
    warn "  Debian:  sudo apt install tesseract-ocr-eng"
    warn "  Fedora:  sudo dnf install tesseract-langpack-eng"
    warn "  Paths:   /usr/share/tessdata, /usr/share/tesseract-ocr/*/tessdata,"
    warn "           /usr/share/tesseract/tessdata, or TESSDATA_PREFIX"
    echo >&2 || true
fi

# ── Install bundled libs, then binaries ───────────────────────────────────────
# The libs go first. An install cut off part way (the app that ran it quit,
# a crash) must never leave a new daemon or GUI next to the old libs it was
# not built against. Old libs this tarball replaces are removed only after
# the new binaries are in place.

# Bundled native libs (portable releases). Never dump into $PREFIX/lib itself:
# v0.4.0 put Ubuntu 22.04 libcrypto.so.3 there, and both binaries' RUNPATH
# ($ORIGIN/../lib) made that copy win over /usr/lib - OPENSSL_3.2.0 not found
# when the GUI loaded system libcryptsetup.
#
# v0.4.1+ layout (matches the stamped RUNPATHs):
#   $PREFIX/lib/scuffed-stat-tracker/ocr  ← daemon
#   $PREFIX/lib/scuffed-stat-tracker/gui  ← GUI (libxdo only)
is_openssl_lib() {
    local base="$1"
    [[ "$base" == libcrypto.so* || "$base" == libssl.so* ]]
}

install_bundled_tree() {
    local src="$1" dest="$2"
    local count=0
    INSTALLED_LIB_COUNT=0
    [[ -d "$src" ]] || return 0
    local f rel base dest_file
    while IFS= read -r -d '' f; do
        rel="${f#"$src"/}"
        base="$(basename "$f")"
        if is_openssl_lib "$base"; then
            warn "skipping bundled OpenSSL $rel (host libcrypto/libssl must win)"
            continue
        fi
        dest_file="$dest/$rel"
        mkdir -p "$(dirname "$dest_file")"
        atomic_install "$f" "$dest_file" 755
        MANIFEST_ENTRIES+=("$dest_file")
        count=$((count + 1))
    done < <(find "$src" -type f -print0)
    INSTALLED_LIB_COUNT=$count
}

# Before any live file is replaced. The check runs a copy staged under
# LIB_DIR, on the install filesystem, not the package tree. Updates extract
# under TMPDIR, and a noexec /tmp makes execve of that copy fail with
# EACCES (status 126) even when the binary can load. The staged tree keeps
# bin/ next to lib/scuffed-stat-tracker so $ORIGIN still resolves, and it
# skips bundled OpenSSL the way the install does. cp follows a symlink,
# so a package binary that is a link is copied as the file it names.
# The stage is removed on every way out, including a signal or a failed
# copy, so a cancelled install does not leave a second copy of the
# binaries and libs. SIGKILL cannot be caught; uninstall removes it.
# Later the same folder holds the previous libs until the new binaries load.

# One install at a time: two would share the stage, the held copies and the
# manifest. The lock is on the folder itself, so it leaves no file behind,
# and it ends with this process. Without flock, or on a filesystem that
# cannot lock, the install goes on as before.
LOCK_WAIT=180
if [[ "${SCUFFED_LOCK_WAIT:-}" =~ ^[1-9][0-9]*$ ]]; then
    LOCK_WAIT="$SCUFFED_LOCK_WAIT"
fi
mkdir -p "$BIN_DIR"
if command -v flock >/dev/null 2>&1 && [[ -r "$BIN_DIR" ]]; then
    # The app holds the lock for its whole update and hands it over as an open
    # descriptor. Locking that one again succeeds at once.
    LOCK_FD="${SCUFFED_INSTALL_LOCK_FD:-}"
    if [[ ! "$LOCK_FD" =~ ^[0-9]+$ || ! "/dev/fd/$LOCK_FD" -ef "$BIN_DIR" ]]; then
        exec {LOCK_FD}<"$BIN_DIR"
    fi
    lock_rc=0
    flock -n -E 75 "$LOCK_FD" 2>/dev/null || lock_rc=$?
    if [[ "$lock_rc" -eq 75 ]]; then
        info "Another install is running. Waiting for it to finish."
        lock_rc=0
        flock -w "$LOCK_WAIT" -E 75 "$LOCK_FD" 2>/dev/null || lock_rc=$?
        if [[ "$lock_rc" -eq 75 ]]; then
            error "Another install is still running, so nothing was changed. Run this again when it is done."
            exit 1
        fi
    fi
fi

SMOKE_STAGE="$LIB_DIR/.scuffed-stat-tracker-smoke"
remove_smoke_stage() { rm -rf -- "$SMOKE_STAGE"; }
# 1 while live files are being replaced and the previous ones are held.
REPLACING=0
finish() {
    local status=$?
    trap '' HUP INT TERM
    if [[ "$REPLACING" -eq 1 ]]; then
        roll_back
        # Any other stop printed its own reason, and the app shows only the
        # last line.
        if [[ "$status" -ge 128 ]]; then
            error "The install was cut off. $restore_note"
        fi
    fi
    if [[ -n "${ATOMIC_TMP:-}" ]]; then
        rm -f -- "$ATOMIC_TMP"
    fi
    remove_smoke_stage
}
trap finish EXIT
trap 'exit 129' HUP
trap 'exit 130' INT
trap 'exit 143' TERM
rm -rf -- "$SMOKE_STAGE"
mkdir -p "$SMOKE_STAGE/bin" \
    "$SMOKE_STAGE/lib/scuffed-stat-tracker/ocr" \
    "$SMOKE_STAGE/lib/scuffed-stat-tracker/gui"
cp -f -- "$DAEMON_BIN" "$SMOKE_STAGE/bin/scuffed-stat-tracker"
cp -f -- "$GUI_BIN" "$SMOKE_STAGE/bin/stat-tracker-gui"
chmod 755 "$SMOKE_STAGE/bin/scuffed-stat-tracker" "$SMOKE_STAGE/bin/stat-tracker-gui"
if [[ -d "$PKG_ROOT/lib/scuffed-stat-tracker" ]]; then
    while IFS= read -r -d '' f; do
        base="$(basename "$f")"
        if is_openssl_lib "$base"; then
            continue
        fi
        rel="${f#"$PKG_ROOT/lib/scuffed-stat-tracker"/}"
        mkdir -p "$SMOKE_STAGE/lib/scuffed-stat-tracker/$(dirname -- "$rel")"
        cp -a -- "$f" "$SMOKE_STAGE/lib/scuffed-stat-tracker/$rel"
    done < <(find "$PKG_ROOT/lib/scuffed-stat-tracker" -type f -print0)
elif [[ -d "$PKG_ROOT/lib" ]] && compgen -G "$PKG_ROOT/lib/*" >/dev/null; then
    for f in "$PKG_ROOT/lib"/*; do
        [[ -f "$f" ]] || continue
        base="$(basename "$f")"
        if is_openssl_lib "$base"; then
            continue
        fi
        cp -a -- "$f" "$SMOKE_STAGE/lib/scuffed-stat-tracker/ocr/$base"
    done
fi
smoke_failed=0
if ! smoke_check_one "$SMOKE_STAGE/bin/scuffed-stat-tracker" "daemon" \
    "This tracker cannot load, so nothing already installed was replaced."; then
    smoke_failed=1
elif ! smoke_check_one "$SMOKE_STAGE/bin/stat-tracker-gui" "desktop app" \
    "The desktop app cannot load, so nothing already installed was replaced."; then
    smoke_failed=1
fi
remove_smoke_stage
if [[ "$smoke_failed" -ne 0 ]]; then
    exit 1
fi

# Save the installed binaries and libs before any library from this tarball
# is written. A hard link keeps the inode, so a running tracker does not
# treat the restored file as a new binary. cp -a is the fallback when
# the link cannot be made. Uninstall removes a hold a kill left behind.
BUNDLE_SRC="$PKG_ROOT/lib/scuffed-stat-tracker"
BUNDLE_DEST="$LIB_DIR/scuffed-stat-tracker"
LIB_HOLD="$SMOKE_STAGE/previous"
DAEMON_HOLD="$BIN_DIR/.scuffed-stat-tracker.previous"
GUI_HOLD="$BIN_DIR/.stat-tracker-gui.previous"
copy_aside() {
    local src="$1" dest="$2"
    rm -f -- "$dest"
    if [[ -f "$src" && ! -L "$src" ]]; then
        ln -- "$src" "$dest" 2>/dev/null && return 0
        cp -a -- "$src" "$dest"
        return
    fi
    if [[ -e "$src" || -L "$src" ]]; then
        cp -a -- "$src" "$dest"
    fi
}
put_back() {
    local live="$1" held="$2"
    if [[ "$held" -ef "$live" ]]; then
        # Not replaced yet: both names are the same file, which mv leaves.
        rm -f -- "$held"
    elif [[ -e "$held" || -L "$held" ]]; then
        mv -f -- "$held" "$live"
    else
        rm -f -- "$live"
    fi
}
# New files are renamed into place, so a hard link keeps the old content.
hold_libs() {
    [[ -d "$BUNDLE_DEST" ]] || return 0
    mkdir -p "$SMOKE_STAGE" || return 1
    cp -al -- "$BUNDLE_DEST/." "$LIB_HOLD" 2>/dev/null && return 0
    rm -rf -- "$LIB_HOLD"
    cp -a -- "$BUNDLE_DEST/." "$LIB_HOLD"
}
put_back_libs() {
    local live="$BUNDLE_DEST" new="$SMOKE_STAGE/new"
    if [[ -d "$live" ]]; then
        live="$(cd -P -- "$live" && pwd)" || return 1
        mkdir -p "$SMOKE_STAGE" || return 1
        mv -- "$live" "$new" || return 1
    fi
    [[ -d "$LIB_HOLD" ]] || return 0
    if ! mv -- "$LIB_HOLD" "$live"; then
        mv -- "$new" "$live" || true
        return 1
    fi
}
roll_back() {
    # Runs once and to the end. A signal half way would start it again from
    # `finish`, which would take the files just put back for the new ones.
    trap '' HUP INT TERM
    local ok=1
    put_back_libs || ok=0
    put_back "$BIN_DIR/scuffed-stat-tracker" "$DAEMON_HOLD" || ok=0
    put_back "$BIN_DIR/stat-tracker-gui" "$GUI_HOLD" || ok=0
    REPLACING=0
    if [[ "$ok" -eq 0 ]]; then
        error "Could not put every previous file back. Run the install again."
    fi
}
note_if_previous_cannot_load() {
    local restored="$BIN_DIR/scuffed-stat-tracker" out status
    [[ -f "$restored" ]] || return 0
    out="$(run_smoke_version "$restored")" && status=0 || status=$?
    if [[ "$status" -ne 0 ]]; then
        error "The previous tracker cannot load either (status $status). Reinstall the previous version."
        if [[ -n "$out" ]]; then
            printf '%s\n' "$out" >&2 || true
        fi
    fi
}
if ! copy_aside "$BIN_DIR/scuffed-stat-tracker" "$DAEMON_HOLD" \
    || ! copy_aside "$BIN_DIR/stat-tracker-gui" "$GUI_HOLD" \
    || ! hold_libs; then
    rm -f -- "$DAEMON_HOLD" "$GUI_HOLD"
    error "Could not save the installed files before replacing them, so they were left as they are."
    exit 1
fi
if [[ -e "$DAEMON_HOLD" && -e "$GUI_HOLD" ]]; then
    restore_note="The previous copies were put back."
elif [[ -e "$DAEMON_HOLD" ]]; then
    restore_note="The previous tracker was put back. The new desktop app was removed."
elif [[ -e "$GUI_HOLD" ]]; then
    restore_note="The previous desktop app was put back. The new tracker was removed."
else
    restore_note="The new copy was removed."
fi
REPLACING=1

if [[ -d "$BUNDLE_SRC" ]]; then
    install_bundled_tree "$BUNDLE_SRC" "$BUNDLE_DEST"
    info "Installed $INSTALLED_LIB_COUNT bundled libs → $BUNDLE_DEST"
    info "  daemon RUNPATH \$ORIGIN/../lib/scuffed-stat-tracker/ocr"
    info "  GUI    RUNPATH \$ORIGIN/../lib/scuffed-stat-tracker/gui"
elif [[ -d "$PKG_ROOT/lib" ]] && compgen -G "$PKG_ROOT/lib/*" >/dev/null; then
    # Older tarball with a flat lib/. Isolate into the private OCR dir and
    # skip OpenSSL so a mixed upgrade cannot re-shadow system libcrypto.
    warn "flat lib/ layout (pre-0.4.1 tarball): installing into $BUNDLE_DEST/ocr, skipping OpenSSL"
    mkdir -p "$BUNDLE_DEST/ocr"
    count=0
    for f in "$PKG_ROOT/lib"/*; do
        [[ -f "$f" ]] || continue
        base="$(basename "$f")"
        if is_openssl_lib "$base"; then
            warn "skipping bundled OpenSSL $base (host libcrypto/libssl must win)"
            continue
        fi
        atomic_install "$f" "$BUNDLE_DEST/ocr/$base" 755
        MANIFEST_ENTRIES+=("$BUNDLE_DEST/ocr/$base")
        count=$((count + 1))
    done
    info "Installed $count bundled libs → $BUNDLE_DEST/ocr"
fi

atomic_install "$DAEMON_BIN" "$BIN_DIR/scuffed-stat-tracker" 755
atomic_install "$GUI_BIN" "$BIN_DIR/stat-tracker-gui" 755
if ! smoke_check_one "$BIN_DIR/scuffed-stat-tracker" "daemon" \
    "The installed tracker cannot load. $restore_note"; then
    roll_back
    note_if_previous_cannot_load
    exit 1
fi
if ! smoke_check_one "$BIN_DIR/stat-tracker-gui" "desktop app" \
    "The installed app cannot load. $restore_note"; then
    roll_back
    note_if_previous_cannot_load
    exit 1
fi
REPLACING=0
rm -f -- "$DAEMON_HOLD" "$GUI_HOLD"
remove_smoke_stage
trap - EXIT HUP INT TERM
SMOKE_OK=1
MANIFEST_ENTRIES+=("$BIN_DIR/scuffed-stat-tracker" "$BIN_DIR/stat-tracker-gui")
info "Installed binaries → $BIN_DIR"

if [[ -f "$PKG_ROOT/uninstall.sh" ]]; then
    atomic_install "$PKG_ROOT/uninstall.sh" "$BIN_DIR/scuffed-stat-tracker-uninstall" 755
    MANIFEST_ENTRIES+=("$BIN_DIR/scuffed-stat-tracker-uninstall")
    info "Installed uninstaller → $BIN_DIR/scuffed-stat-tracker-uninstall"
fi

# The installed uninstaller sources this from lib/scuffed-stat-tracker
# when it is not sitting next to the script (the $PREFIX/bin copy).
if [[ -f "$PKG_ROOT/install-paths.sh" ]]; then
    atomic_install "$PKG_ROOT/install-paths.sh" "$LIST_DEST" 644
    MANIFEST_ENTRIES+=("$LIST_DEST")
fi

# License texts. The tarball path is the directory uninstall removes files
# from, via the manifest. A tree with no license dir (an older tarball) is
# left unchanged.
LICENSE_SRC="$PKG_ROOT/share/licenses/scuffed-stat-tracker"
if [[ -d "$LICENSE_SRC" ]]; then
    LICENSE_DEST="$(_path_or_die licenses scuffed-stat-tracker)"
    while IFS= read -r -d '' f; do
        rel="${f#"$LICENSE_SRC"/}"
        dest_file="$LICENSE_DEST/$rel"
        mkdir -p "$(dirname "$dest_file")"
        atomic_install "$f" "$dest_file" 644
        MANIFEST_ENTRIES+=("$dest_file")
    done < <(find "$LICENSE_SRC" -type f -print0)
    info "Installed license texts → $LICENSE_DEST"
fi

# Upgrade cleanup: v0.4.0 wrote sonames into $PREFIX/lib (the GUI RUNPATH).
# Delete those leftover files if our previous manifest listed them, especially
# libcrypto/libssl which break hosts with a newer system OpenSSL.
if [[ -f "$MANIFEST" ]]; then
    while IFS= read -r line; do
        [[ "$line" == /* ]] || continue
        rel="${line#"$LIB_DIR"/}"
        # Only flat files we previously dumped into $PREFIX/lib - not the
        # new private tree ($LIB_DIR/scuffed-stat-tracker/…).
        if [[ "$rel" == "$line" || "$rel" == */* ]]; then
            continue
        fi
        if [[ -f "$line" || -L "$line" ]]; then
            rm -f "$line"
            REMOVED_ENTRIES+=("$line")
        fi
    done < "$MANIFEST"
    if [[ ${#REMOVED_ENTRIES[@]} -gt 0 ]]; then
        info "Removed ${#REMOVED_ENTRIES[@]} leftover v0.4.0 lib(s) from $LIB_DIR"
    fi
fi

# Tesseract 5 bundles libtesseract.so.5. An older install left
# libtesseract.so.4 (and sometimes libtesseract.so.4.*) in the private OCR
# directory. Drop that soname when this tarball does not ship it, and take
# it off the manifest so a later uninstall cannot leave the file behind.
drop_replaced_tesseract4() {
    local ocr="$BUNDLE_DEST/ocr" old base
    [[ -d "$ocr" ]] || return 0
    shopt -s nullglob
    for old in "$ocr"/libtesseract.so.4 "$ocr"/libtesseract.so.4.*; do
        [[ -e "$old" || -L "$old" ]] || continue
        base="$(basename "$old")"
        if [[ -d "$BUNDLE_SRC" ]]; then
            [[ -f "$BUNDLE_SRC/ocr/$base" ]] && continue
        elif [[ -f "$PKG_ROOT/lib/$base" ]]; then
            continue
        fi
        rm -f -- "$old"
        REMOVED_ENTRIES+=("$old")
        info "Removed leftover $base from $ocr"
    done
    shopt -u nullglob
}
drop_replaced_tesseract4

# Bundled runtime eng model → user tessdata dir (first-priority lookup, no root,
# no distro tessdata package needed). Never clobber a user's own eng model
# (e.g. a tuned koverwatch or hand-placed eng.traineddata).
BUNDLED_ENG="$PKG_ROOT/tessdata/eng.traineddata"
USER_TESSDATA_DIR="$DATA_ROOT/tessdata"
USER_ENG="$USER_TESSDATA_DIR/eng.traineddata"
# An older installer that was stopped mid-copy left the start of the model.
# That is not the user's own: every byte it has matches the bundled one.
cut_short_copy() {
    local copy="$1" full="$2" have
    have="$(wc -c < "$copy")" || return 1
    ((have < $(wc -c < "$full"))) && cmp -s -n "$have" "$copy" "$full"
}
if [[ -f "$BUNDLED_ENG" ]]; then
    if [[ -f "$USER_ENG" ]] && ! cut_short_copy "$USER_ENG" "$BUNDLED_ENG"; then
        info "eng.traineddata already present at $USER_ENG, keeping yours (not overwriting)."
    else
        atomic_install "$BUNDLED_ENG" "$USER_ENG" 644
        MANIFEST_ENTRIES+=("$USER_ENG")
        info "Installed bundled eng.traineddata → $USER_ENG"
    fi
fi

# Bundled game-font model (koverwatch). Unlike eng, the release bundle is the
# canonical source for this file - most machines cannot regenerate it locally
# (text2image hangs/segfaults on pango >= 1.56) - so a differing existing copy
# is replaced, with a .bak kept for anyone who genuinely self-trained one.
# A second change must not overwrite that .bak: the next is .bak.1, and so on.
# The app does the same (core/setup.rs).
model_backup_path() {
    local model="$1" bak="$1.bak" n=0
    while [[ -e "$bak" || -L "$bak" ]] && ! cmp -s "$model" "$bak"; do
        n=$((n + 1))
        bak="$model.bak.$n"
    done
    printf '%s\n' "$bak"
}
BUNDLED_KOV="$PKG_ROOT/tessdata/koverwatch.traineddata"
USER_KOV="$USER_TESSDATA_DIR/koverwatch.traineddata"
if [[ -f "$BUNDLED_KOV" ]]; then
    # The copy "Install reading model" in the app puts back. It cannot be in
    # PREFIX/share: for ~/.local that is the user's own model folder.
    RELEASE_KOV="$BUNDLE_DEST/tessdata/koverwatch.traineddata"
    atomic_install "$BUNDLED_KOV" "$RELEASE_KOV" 644
    MANIFEST_ENTRIES+=("$RELEASE_KOV")
    if [[ -f "$USER_KOV" ]] && cmp -s "$BUNDLED_KOV" "$USER_KOV"; then
        info "koverwatch.traineddata already up to date at $USER_KOV"
    else
        if [[ -f "$USER_KOV" ]]; then
            kov_bak="$(model_backup_path "$USER_KOV")"
            atomic_install "$USER_KOV" "$kov_bak" 644
            info "Existing koverwatch.traineddata backed up → $kov_bak"
        fi
        atomic_install "$BUNDLED_KOV" "$USER_KOV" 644
        MANIFEST_ENTRIES+=("$USER_KOV")
        info "Installed bundled koverwatch.traineddata → $USER_KOV"
    fi
fi

if [[ ":$PATH:" != *":$BIN_DIR:"* && ":$PATH:" != *":$BIN_LINK:"* ]]; then
    warn "$BIN_DIR is not in your shell PATH."
    warn "Add this to your shell config (~/.bashrc, ~/.zshrc, etc.):"
    warn "    export PATH=\"$BIN_DIR:\$PATH\""
    warn "App launchers (AerynOS / Cosmic / GNOME) often omit this dir even"
    warn "when a terminal has it. The .desktop Exec is an absolute path so"
    warn "the menu does not depend on session PATH."
fi

if [[ -n "$SKIP_INTEGRATION" ]]; then
    info "SKIP_INTEGRATION set: skipping desktop entry and systemd unit (binaries only)"
else
    # ── Desktop entry ─────────────────────────────────────────────────────────
    write_desktop_entry "$ASSETS_DIR/$DESKTOP" "$DESKTOP_DIR/$DESKTOP" "$(absolute_gui_bin)"
    MANIFEST_ENTRIES+=("$DESKTOP_DIR/$DESKTOP")
    refresh_desktop_database "$DESKTOP_DIR"
    info "Installed desktop entry → $DESKTOP_DIR (Exec=$(absolute_gui_bin))"

    # ── systemd user service (installed, NOT enabled) ─────────────────────────
    # ExecStart is rewritten to the absolute PREFIX binary. The template's
    # %h/.local/bin path is wrong for any other PREFIX. The session oneshot
    # imports WAYLAND_DISPLAY / DISPLAY (Sway and Hyprland do not, and
    # graphical-session.target does not either).
    UNIT_LIB="$PKG_ROOT/systemd-unit.sh"
    HELPER_SRC="$PKG_ROOT/import-session-env.sh"
    SESSION_UNIT="scuffed-stat-tracker-session.service"
    if [[ ! -f "$UNIT_LIB" || ! -f "$HELPER_SRC" || ! -f "$ASSETS_DIR/$SESSION_UNIT" ]]; then
        error "missing systemd session files (systemd-unit.sh, import-session-env.sh, assets/$SESSION_UNIT)"
        exit 1
    fi
    # shellcheck source=systemd-unit.sh
    source "$UNIT_LIB"
    DAEMON_EXEC="$(absolute_install_path "$BIN_DIR/scuffed-stat-tracker")"
    HELPER_DEST="$(absolute_install_path "$LIB_DIR/scuffed-stat-tracker/import-session-env.sh")"
    install_user_units "$ASSETS_DIR" "$SYSTEMD_DIR" "$DAEMON_EXEC" "$HELPER_SRC" "$HELPER_DEST"
    MANIFEST_ENTRIES+=(
        "$HELPER_DEST"
        "$SYSTEMD_DIR/$UNIT"
        "$SYSTEMD_DIR/$SESSION_UNIT"
    )
    if [[ -n "${DATA_DIR_DROPIN:-}" && -f "$DATA_DIR_DROPIN" ]]; then
        MANIFEST_ENTRIES+=("$DATA_DIR_DROPIN")
        if [[ "$DATA_DIR_DROPIN_WRITTEN" -eq 1 ]]; then
            info "Custom data_dir is outside the unit sandbox: wrote $DATA_DIR_DROPIN"
        fi
    fi
    SYSTEMCTL_BIN="${SCUFFED_SYSTEMCTL:-systemctl}"
    if [[ -x "$SYSTEMCTL_BIN" ]] || command -v "$SYSTEMCTL_BIN" &>/dev/null; then
        "$SYSTEMCTL_BIN" --user daemon-reload 2>/dev/null || true
    fi
    # Import into this user manager now, and write session.env for the unit.
    # Soft-fail: no user bus (SSH, install before login) must not abort.
    if ! "$HELPER_DEST"; then
        warn "session environment was not imported; the oneshot retries when the daemon starts"
    fi
    # After the session import, so a restarted daemon starts with it.
    # Reaching here means both load checks passed (SMOKE_OK=1). The
    # helper skips the restart when that argument is not 1.
    if [[ "$(restart_running_daemon "$SYSTEMCTL_BIN" "$SMOKE_OK")" == restarted ]]; then
        info "Restarted the running tracker service on the new version (a game in progress is not kept)"
    fi
    info "Installed systemd service → $SYSTEMD_DIR (this installer does not enable or disable it)"
    info "ExecStart=$DAEMON_EXEC"
    INSTALLED_UNITS=1
fi

# ── Install manifest ──────────────────────────────────────────────────────────
# One absolute path per line. uninstall.sh removes exactly these entries.
# The manifest path is itself an entry so it does not linger. config.toml
# is not an installed file and is never recorded here.
# Union with any previous manifest so an upgrade that drops a file still
# leaves the old copy removable by the uninstaller.

MANIFEST_ENTRIES+=("$MANIFEST")
mkdir -p "$MANIFEST_DIR"
if [[ -n "$MANIFEST_TWIN" ]]; then
    if mkdir -p -- "${MANIFEST_TWIN%/*}" 2>/dev/null && [[ -w "${MANIFEST_TWIN%/*}" ]]; then
        MANIFEST_ENTRIES+=("$MANIFEST_TWIN")
    else
        MANIFEST_TWIN=""
    fi
fi
# An older install recorded the programs under the link. The uninstaller
# stops at a path through a link, and the real paths are recorded now.
if [[ "$BIN_LINK" != "$BIN_DIR" ]]; then
    for name in scuffed-stat-tracker stat-tracker-gui scuffed-stat-tracker-uninstall; do
        REMOVED_ENTRIES+=("$BIN_LINK/$name")
    done
fi
{
    for old in "$MANIFEST" "$MANIFEST_TWIN"; do
        [[ -f "$old" ]] || continue
        if [[ ${#REMOVED_ENTRIES[@]} -gt 0 ]]; then
            grep -Fvx -f <(printf '%s\n' "${REMOVED_ENTRIES[@]}") "$old" || true
        else
            cat "$old"
        fi
    done
    printf '%s\n' "${MANIFEST_ENTRIES[@]}"
} | sort -u > "$MANIFEST.tmp"
mv "$MANIFEST.tmp" "$MANIFEST"
info "Wrote install manifest → $MANIFEST"
if [[ -n "$MANIFEST_TWIN" ]]; then
    cp -f -- "$MANIFEST" "$MANIFEST_TWIN.tmp"
    mv -f -- "$MANIFEST_TWIN.tmp" "$MANIFEST_TWIN"
    info "The same manifest is at $MANIFEST_TWIN"
fi

# ── Smoke check ───────────────────────────────────────────────────────────────
# The package copy was checked before anything was replaced, and the
# installed copy was checked before this point. SMOKE_OK is 1 here.
# start_enabled_daemon reads it and will not start a binary that did not load.

# Optional tray (Hide-to-tray). Missing is fine - the Iced window still starts.
appindicator_found=0
if ldconfig -p 2>/dev/null | grep -qE 'libayatana-appindicator3|libappindicator3'; then
    appindicator_found=1
else
    for p in /usr/lib/libayatana-appindicator3.so.1 \
             /usr/lib64/libayatana-appindicator3.so.1 \
             /usr/lib/x86_64-linux-gnu/libayatana-appindicator3.so.1 \
             /usr/lib/libappindicator3.so.1 \
             /usr/lib64/libappindicator3.so.1 \
             /usr/lib/x86_64-linux-gnu/libappindicator3.so.1; do
        if [[ -e "$p" ]]; then
            appindicator_found=1
            break
        fi
    done
fi
if [[ "$appindicator_found" -eq 0 ]]; then
    warn "Ayatana AppIndicator not found. stat-tracker-gui will start without a tray."
    warn "Hide-to-tray needs libayatana-appindicator3 (or libappindicator3)."
    warn "  Debian/Ubuntu: sudo apt install libayatana-appindicator3-1"
    warn "  Fedora:        sudo dnf install libayatana-appindicator-gtk3"
    warn "  Arch:          sudo pacman -S libayatana-appindicator"
    warn "AerynOS may not ship this package; the window still works."
fi

# ── Autostart ─────────────────────────────────────────────────────────────────
# The in-app updater stops the tracker before it installs and starts it again
# when the install ends. If the app quit during the install, start it here,
# but only when the stop came from this update (see start_enabled_daemon).
# bootstrap.sh exports STAT_TRACKER_BOOTSTRAP_STARTED; a plain ./install.sh
# run has none and never starts the unit. The app (rc.8 on) sets
# STAT_TRACKER_KEEP_STOPPED=1 when the tracker was not running as the update
# began: the player stopped it, so it stays stopped.
if [[ "$INSTALLED_UNITS" -eq 1 ]]; then
    case "$(start_enabled_daemon "$SYSTEMCTL_BIN" "${STAT_TRACKER_BOOTSTRAP_STARTED:-}" "$SMOKE_OK" \
        "${STAT_TRACKER_KEEP_STOPPED:-}")" in
        started)
            info "Starting the tracker service again (this update had stopped it)"
            ;;
        failed)
            warn "Autostart is on, but the tracker service did not start."
            warn "Start it from the app, or run: systemctl --user start $UNIT"
            ;;
        skip-smoke)
            # The load checks exit before this when a binary cannot load.
            # start_enabled_daemon still returns this word if SMOKE_OK is not 1.
            info "The tracker service is stopped. Not starting it: the daemon --version check failed."
            ;;
        skip-kept-stopped)
            info "The tracker service is stopped. Not starting it: it was not running when the update began."
            ;;
        skip-*)
            info "The tracker service is stopped. Start it from the app when you want it."
            ;;
    esac
fi

# ── Done ──────────────────────────────────────────────────────────────────────
# Human-facing summary to stderr too - stdout stays reserved for machine output
# (there is none), so an output-parsing caller never sees install chatter.

{
    echo
    echo -e "${GRN}Installation complete.${NC}"
    echo
    echo "  Launch the app:   $(absolute_gui_bin)"
    echo "  Or find it in your application launcher: Scuffed Stat Tracker"
    echo "  If the launcher is stale: update-desktop-database $DESKTOP_DIR"
    echo
    echo "  The GUI Settings page has Start / Stop and Start on login."
    echo "  Autostart (systemd) starts the daemon automatically on login."
    if [[ "$INSTALLED_UNITS" -eq 1 ]]; then
        echo "  The user unit loads ~/.config/scuffed-stat-tracker/session.env"
        echo "  (WAYLAND_DISPLAY, DISPLAY, XDG_CURRENT_DESKTOP, XDG_SESSION_TYPE,"
        echo "  KDE_SESSION_VERSION)."
        echo "  On Sway/Hyprland those are read from the compositor each start."
        echo "  If you installed with no graphical session, start the daemon"
        echo "  again after login. The oneshot retries. See the README if"
        echo "  capture stays on CaptureBackend::None."
    fi
    echo
    echo "  First run: open the GUI, go to Settings, paste your server URL"
    echo "  and daemon token (from the web UI under My Stats → Daemon Tokens)."
    echo
    echo "  Keyboard: Tab capture and the companion shortcut read /dev/input."
    echo "  Your user must be in the input group:"
    echo "      sudo usermod -aG input \$USER"
    echo "  Then log out and back in. A new terminal does not pick up the group."
    echo
    echo "  Uninstall:        scuffed-stat-tracker-uninstall   (--purge removes data/config too)"
    echo
    echo "  Source rebuilds (dev): crates/stat-tracker/install.sh (requires cargo)."
    echo
} >&2 || true
