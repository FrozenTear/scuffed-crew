#!/usr/bin/env bash
set -euo pipefail

REPO_ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
# Honor PREFIX the same way the tarball installer does. The systemd unit's
# ExecStart is rewritten to this path; the template's %h/.local/bin is only
# the default.
ASSETS="$REPO_ROOT/crates/stat-tracker/assets"
DIST="$REPO_ROOT/crates/stat-tracker/dist"
# shellcheck source=dist/install-paths.sh
source "$DIST/install-paths.sh"
PREFIX="${PREFIX:-$HOME/.local}"
_named() {
    install_path_named "$HOME" "$PREFIX" "$1" "$2"
}
BIN_DIR="${SCUFFED_BIN_DIR:-$(dirname "$(_named bin scuffed-stat-tracker)")}"
LIB_DIR="${SCUFFED_LIB_DIR:-$(dirname "$(_named libdir scuffed-stat-tracker)")}"
DESKTOP_DIR="$(dirname "$(_named desktop scuffed-stat-tracker.desktop)")"
SYSTEMD_DIR="$(dirname "$(_named unit scuffed-stat-tracker.service)")"
MANIFEST="$(_named manifest install-manifest.txt)"
MANIFEST_DIR="$(dirname "$MANIFEST")"
# Absolute paths this run writes. The manifest is the only set uninstall
# may remove. config.toml is created by the app and is not recorded.
MANIFEST_ENTRIES=()

RED='\033[0;31m'
YLW='\033[1;33m'
GRN='\033[0;32m'
NC='\033[0m'

# All logging goes to stderr; stdout is reserved for any machine-parseable
# output. Mirrors the bootstrap.sh fix (3cd2c0c): a log line on stdout there
# shifted a mapfile parse and broke the release fetch. error() was already on
# stderr: info()/warn() now match it.
info()  { echo -e "${GRN}[install]${NC} $*" >&2; }
warn()  { echo -e "${YLW}[ warn ]${NC} $*" >&2; }
error() { echo -e "${RED}[error ]${NC} $*" >&2; }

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
# desktop entry + systemd user unit: so throwaway-PREFIX installs (clean-room
# tests, bootstrap smoke) don't pollute the real $HOME. Unset/empty = full
# install (default, unchanged).
SKIP_INTEGRATION="${SKIP_INTEGRATION:-}"
INSTALLED_UNITS=0

# ── Prerequisites ─────────────────────────────────────────────────────────────

if ! command -v cargo &>/dev/null; then
    error "cargo not found: install Rust from https://rustup.rs"
    exit 1
fi

# Check input group (needed for evdev keyboard monitoring)
if ! groups | grep -qw input; then
    warn "You are not in the 'input' group."
    warn "The daemon reads keyboard events (Tab) from /dev/input, and the"
    warn "companion shortcut does the same. Add your user to the group:"
    warn "    sudo usermod -aG input \$USER"
    warn "Then log out of the desktop session and log back in."
    warn "A new terminal is not enough: open sessions keep the old groups."
    warn "Continuing anyway: you can fix this later."
    echo >&2
fi

# Optional tray (Hide-to-tray). Missing is fine: the Iced window still starts.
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
    warn "Ayatana AppIndicator not found: stat-tracker-gui will start without a tray."
    warn "Hide-to-tray needs libayatana-appindicator3 (or libappindicator3)."
    warn "  Debian/Ubuntu: sudo apt install libayatana-appindicator3-1"
    warn "  Fedora:        sudo dnf install libayatana-appindicator-gtk3"
    warn "  Arch:          sudo pacman -S libayatana-appindicator"
    warn "AerynOS may not ship this package; the window still works."
    echo >&2
fi

# ── OCR dependencies ──────────────────────────────────────────────────────────

# The build below links the Tesseract library whatever `ocr` says, so the
# tesseract check always runs. Only classic OCR needs the model: with
# `ocr = "off"` in config.toml a missing eng.traineddata is a note, not a
# warning. The tracker may still keep classic OCR on (a tracker version that
# cannot turn it off yet, or a missing reader pack), and the member may turn
# it back on, so the note says what to install.
OCR_OFF=0
if config_ocr_is_off "$HOME"; then
    OCR_OFF=1
fi
if ! command -v tesseract &>/dev/null; then
    warn "tesseract not found: OCR will not work for source builds that link system OCR."
    warn "Install:  sudo pacman -S tesseract tesseract-data-eng"
    echo >&2
elif ! { ls /usr/share/tessdata/eng.traineddata \
             /usr/local/share/tessdata/eng.traineddata \
             /usr/share/tesseract/tessdata/eng.traineddata \
             /usr/share/tesseract-ocr/*/tessdata/eng.traineddata \
             "${TESSDATA_PREFIX:-}/eng.traineddata" \
             "${TESSDATA_PREFIX:-}/tessdata/eng.traineddata" 2>/dev/null | grep -q .; }; then
    if [[ "$OCR_OFF" -eq 1 ]]; then
        info "eng.traineddata not found. config.toml asks for classic OCR off, so the tracker may not need it."
        info "It does need it whenever it keeps classic OCR on: a tracker version that cannot turn it off yet, a missing reader pack, or you turn classic OCR back on."
        info "  Arch: tesseract-data-eng · Debian: tesseract-ocr-eng · Fedora: tesseract-langpack-eng"
    else
        warn "eng.traineddata not found. Install your distro's eng tessdata package."
        warn "  Arch: tesseract-data-eng · Debian: tesseract-ocr-eng · Fedora: tesseract-langpack-eng"
        echo >&2
    fi
fi

# ── Build ─────────────────────────────────────────────────────────────────────

info "Building daemon (release)..."
cargo build --release -p scuffed-stat-tracker \
    --bin scuffed-stat-tracker \
    2>&1

info "Building GUI (release, scuffed-stat-tracker-ui / Iced)..."
cargo build --release -p scuffed-stat-tracker-ui \
    --bin stat-tracker-gui \
    2>&1

# ── Install binaries ──────────────────────────────────────────────────────────

mkdir -p "$BIN_DIR"
install -m755 "$REPO_ROOT/target/release/scuffed-stat-tracker" "$BIN_DIR/scuffed-stat-tracker"
install -m755 "$REPO_ROOT/target/release/stat-tracker-gui"     "$BIN_DIR/stat-tracker-gui"
MANIFEST_ENTRIES+=("$BIN_DIR/scuffed-stat-tracker" "$BIN_DIR/stat-tracker-gui")
info "Installed binaries → $BIN_DIR"

# ── Generate koverwatch tessdata ───────────────────────────────────────────────
# Run after install so we use the freshly built binary (which has --generate-tessdata).
# Also avoids the PID-conflict problem if a daemon is already running.

if [[ "$OCR_OFF" -eq 0 ]]; then
    info "OCR will use eng tessdata (default). Koverwatch tessdata can be generated later from the GUI → Settings → Install Koverwatch Tessdata"
fi

# Ensure ~/.local/bin is on PATH (terminals). Launchers often omit it.
if [[ ":$PATH:" != *":$BIN_DIR:"* ]]; then
    warn "$BIN_DIR is not in your shell PATH."
    warn "Add this to your shell config (~/.bashrc, ~/.zshrc, etc.):"
    warn "    export PATH=\"$BIN_DIR:\$PATH\""
    warn "App launchers (AerynOS / Cosmic / GNOME) often omit this dir even"
    warn "when a terminal has it: the .desktop Exec is an absolute path so"
    warn "the menu does not depend on session PATH."
fi

if [[ -n "$SKIP_INTEGRATION" ]]; then
    info "SKIP_INTEGRATION set: skipping desktop entry and systemd unit (binaries only)"
else
    # ── Desktop entry ─────────────────────────────────────────────────────────
    write_desktop_entry "$ASSETS/scuffed-stat-tracker.desktop" \
        "$DESKTOP_DIR/scuffed-stat-tracker.desktop" "$(absolute_gui_bin)"
    MANIFEST_ENTRIES+=("$DESKTOP_DIR/scuffed-stat-tracker.desktop")
    refresh_desktop_database "$DESKTOP_DIR"
    info "Installed desktop entry → $DESKTOP_DIR (Exec=$(absolute_gui_bin))"

    # ── systemd user service (installed, NOT enabled) ─────────────────────────
    # shellcheck source=dist/systemd-unit.sh
    source "$DIST/systemd-unit.sh"
    DAEMON_EXEC="$(absolute_install_path "$BIN_DIR/scuffed-stat-tracker")"
    HELPER_DEST="$(absolute_install_path "$LIB_DIR/scuffed-stat-tracker/import-session-env.sh")"
    install_user_units "$ASSETS" "$SYSTEMD_DIR" "$DAEMON_EXEC" \
        "$DIST/import-session-env.sh" "$HELPER_DEST"
    MANIFEST_ENTRIES+=(
        "$HELPER_DEST"
        "$SYSTEMD_DIR/scuffed-stat-tracker.service"
        "$SYSTEMD_DIR/scuffed-stat-tracker-session.service"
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
    if ! "$HELPER_DEST"; then
        warn "session environment was not imported; the oneshot retries when the daemon starts"
    fi
    # After the session import, so a restarted daemon starts with it.
    if [[ "$(restart_running_daemon "$SYSTEMCTL_BIN" 1)" == restarted ]]; then
        info "Restarted the running tracker service on the new version (a game in progress is not kept)"
    fi
    info "Installed systemd service → $SYSTEMD_DIR (this installer does not enable or disable it)"
    info "ExecStart=$DAEMON_EXEC"
    INSTALLED_UNITS=1
fi

# ── Install manifest ──────────────────────────────────────────────────────────
# Same file the tarball installer writes. One absolute path per line.
MANIFEST_ENTRIES+=("$MANIFEST")
mkdir -p "$MANIFEST_DIR"
{
    if [[ -f "$MANIFEST" ]]; then
        cat "$MANIFEST"
    fi
    printf '%s\n' "${MANIFEST_ENTRIES[@]}"
} | awk 'NF && !seen[$0]++' > "$MANIFEST.tmp"
mv "$MANIFEST.tmp" "$MANIFEST"
info "Wrote install manifest → $MANIFEST"

# ── Done ──────────────────────────────────────────────────────────────────────
# Human-facing summary to stderr too: stdout stays reserved for machine output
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
        echo "  again after login: the oneshot retries."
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
} >&2
