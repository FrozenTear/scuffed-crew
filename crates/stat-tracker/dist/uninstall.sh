#!/usr/bin/env bash
# Removes the tracker from this computer.
# Installed to $PREFIX/bin/scuffed-stat-tracker-uninstall. Also runnable
# from an extracted release, and via `bootstrap.sh --uninstall`.
#
# Usage:
#   scuffed-stat-tracker-uninstall [--purge] [--yes]
#
#   --purge   also delete saved games and settings
#             (the saved crops of your own name and the saved hero
#             portrait pictures are deleted either way)
#   --yes     do not ask (keeps saved games unless --purge)
#
# Removes the files the installer recorded. It does not guess by name,
# except leftover libtesseract.so.4, the load-check stage under lib/,
# and the hidden previous binaries an interrupted update can leave.
# A recorded path with `..`, or one that does not resolve under your home
# folder or the install folder, is left alone. An older install with no
# record shows the original files and asks first. Settings stay unless
# --purge. The file list is shown, and removal waits for a yes, unless
# --yes is set.
#
# If a system package owns this copy, the remove command is printed and
# nothing is deleted.
#
# Env (must match install time):
#   PREFIX        default ~/.local
#   HOME
#   SCUFFED_SYSTEMCTL   stand-in for systemctl
set -euo pipefail

HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
PATHS_FILE=""
if [[ -f "$HERE/install-paths.sh" ]]; then
    PATHS_FILE="$HERE/install-paths.sh"
elif [[ -f "$HERE/../lib/scuffed-stat-tracker/install-paths.sh" ]]; then
    PATHS_FILE="$HERE/../lib/scuffed-stat-tracker/install-paths.sh"
fi
if [[ -z "$PATHS_FILE" ]]; then
    echo "missing install-paths.sh (expected next to uninstall.sh or under lib/scuffed-stat-tracker)" >&2
    exit 1
fi
# shellcheck source=install-paths.sh
source "$PATHS_FILE"

PREFIX="${PREFIX:-${STAT_TRACKER_PREFIX:-$HOME/.local}}"
SYSTEMCTL_BIN="${SCUFFED_SYSTEMCTL:-systemctl}"

RED='\033[0;31m'
YLW='\033[1;33m'
GRN='\033[0;32m'
NC='\033[0m'
info()  { echo -e "${GRN}[uninstall]${NC} $*" >&2; }
warn()  { echo -e "${YLW}[ warn ]${NC} $*" >&2; }
error() { echo -e "${RED}[error ]${NC} $*" >&2; }

require_path() {
    local label="$1"
    local path
    path="$(install_path_named "$HOME" "$PREFIX" "$2" "$3")" || {
        error "install path list has no $label"
        exit 1
    }
    printf '%s\n' "$path"
}

GUI_BIN="$(require_path "GUI binary" bin stat-tracker-gui)"
LIB_DIR="$(require_path "library directory" libdir scuffed-stat-tracker)"
LICENSE_DIR="$(require_path "license texts" licenses scuffed-stat-tracker)"
DATA_DIR="$(require_path "data directory" data scuffed-stat-tracker)"
CONFIG_DIR="$(require_path "config directory" config scuffed-stat-tracker)"
MANIFEST="$(require_path "install manifest" manifest install-manifest.txt)"

PURGE=0
ASSUME_YES=0
for arg in "$@"; do
    case "$arg" in
        --purge) PURGE=1 ;;
        --yes|-y) ASSUME_YES=1 ;;
        -h|--help)
            sed -n '2,28p' "${BASH_SOURCE[0]}" | sed 's/^# \{0,1\}//' >&2
            exit 0
            ;;
        *)
            error "unknown argument: $arg (try --help)"
            exit 1
            ;;
    esac
done

# A system package owns this program: print the command, delete nothing.
# The folder is not consulted.
if [[ -e "$GUI_BIN" || -L "$GUI_BIN" ]]; then
    owner=""
    if owner="$(package_owner_of "$GUI_BIN")"; then
        kind="${owner%% *}"
        pkg="${owner#* }"
        package_remove_command "$kind" "$pkg"
        info "Package manager owns $GUI_BIN. Nothing was removed."
        exit 0
    fi
fi

# Custom saved-games folder from the unit drop-in, when the installer wrote one.
# Read it before any file is removed. The app uses this same folder.
data_dir_from_dropin() {
    local drop="$1" line value
    [[ -f "$drop" ]] || return 1
    grep -q 'scuffed-stat-tracker data_dir drop-in' "$drop" || return 1
    line="$(grep -E '^ReadWritePaths=' "$drop" | head -n 1)" || return 1
    [[ -n "$line" ]] || return 1
    value="${line#ReadWritePaths=}"
    if [[ "$value" == \"*\" ]]; then
        value="${value:1:${#value}-2}"
    fi
    value="${value#-}"
    [[ "$value" == /* ]] || return 1
    printf '%s\n' "$value"
}

DROPIN="$(require_path "data dir drop-in" dropin data-dir.conf)"
if custom="$(data_dir_from_dropin "$DROPIN")"; then
    DATA_DIR="$custom"
fi

# A parent symlink would make a listed path point somewhere else.
parents_are_real() {
    local dir
    dir="$(dirname "$1")"
    while [[ "$dir" != "/" && -n "$dir" && "$dir" != "." ]]; do
        if [[ -L "$dir" ]]; then
            return 1
        fi
        dir="$(dirname "$dir")"
    done
    return 0
}

# A missing unit, or no user service manager, is not a running tracker.
# Anything else from disable is a real failure: stop and delete nothing.
stop_failure_is_harmless() {
    local text
    text="$(printf '%s' "$1" | tr '[:upper:]' '[:lower:]')"
    case "$text" in
        *"not found"*|*"does not exist"*|*"not loaded"*|*"no such file"*|\
        *"failed to connect to bus"*|*"not been booted with systemd"*|\
        *"no medium found"*|*"failed to connect to user scope"*)
            return 0
            ;;
    esac
    return 1
}

# Stop and disable the user service, its timer, and the session unit
# before any file is removed. A restart must not rewrite a unit we delete.
disable_user_units() {
    if [[ ! -x "$SYSTEMCTL_BIN" ]] && ! command -v "$SYSTEMCTL_BIN" >/dev/null 2>&1; then
        error "Could not stop the tracker. Nothing was removed."
        exit 1
    fi
    local unit err state
    while read -r unit; do
        [[ -n "$unit" ]] || continue
        err=""
        if ! err="$("$SYSTEMCTL_BIN" --user disable --now "$unit" 2>&1)"; then
            if ! stop_failure_is_harmless "$err"; then
                error "Could not stop the tracker. Nothing was removed."
                exit 1
            fi
        fi
        if [[ "$unit" == "scuffed-stat-tracker.service" ]]; then
            state="$("$SYSTEMCTL_BIN" --user is-active "$unit" 2>/dev/null || true)"
            state="${state%%$'\n'*}"
            case "$state" in
                active|activating)
                    error "The tracker is still running. Nothing was removed."
                    exit 1
                    ;;
            esac
        fi
    done < <(systemd_units_to_disable)
}

# True when $1 is a child of $2, not $2 itself.
path_strictly_inside() {
    local path="$1" root="$2"
    [[ -n "$root" && "$path" == "$root"/* ]]
}

# Reject `..` and patterns. Resolve the parent and require the file to sit
# under the home folder or the install folder. Prints that resolved path.
confine_file() {
    local path="$1"
    [[ "$path" == /* ]] || return 1
    case "$path" in
        *'*'*|*'?'*|*'['*) return 1 ;;
        ..|../*|*/..|*/../*) return 1 ;;
    esac
    local parent name canon_parent canon_home canon_prefix resolved
    parent="$(dirname -- "$path")"
    name="$(basename -- "$path")"
    [[ -n "$name" && "$name" != "." && "$name" != ".." ]] || return 1
    [[ -d "$parent" && ! -L "$parent" ]] || return 1
    canon_parent="$(cd -P -- "$parent" && pwd)" || return 1
    resolved="$canon_parent/$name"
    if [[ -d "$HOME" ]]; then
        canon_home="$(cd -P -- "$HOME" && pwd)" || return 1
    else
        canon_home="$HOME"
    fi
    if [[ -d "$PREFIX" ]]; then
        canon_prefix="$(cd -P -- "$PREFIX" && pwd)" || return 1
    else
        canon_prefix="$PREFIX"
    fi
    if path_strictly_inside "$resolved" "$canon_home" \
        || path_strictly_inside "$resolved" "$canon_prefix"; then
        printf '%s\n' "$resolved"
        return 0
    fi
    return 1
}

# Exact absolute paths only. A glob character is not expanded.
# Each path must resolve under the home folder or the install folder.
declare -a REMOVE_FILES=()
declare -a SKIPPED_FILES=()
if [[ -f "$MANIFEST" ]]; then
    while IFS= read -r line || [[ -n "$line" ]]; do
        line="${line#"${line%%[![:space:]]*}"}"
        line="${line%"${line##*[![:space:]]}"}"
        [[ -n "$line" ]] || continue
        [[ "$line" == /* ]] || continue
        resolved=""
        if ! resolved="$(confine_file "$line")"; then
            if [[ -e "$line" || -L "$line" ]] && ! parents_are_real "$line"; then
                SKIPPED_FILES+=("$line")
            else
                warn "not removing $line (outside your home folder and the install folder)"
            fi
            continue
        fi
        REMOVE_FILES+=("$resolved")
    done < "$MANIFEST"
else
    while read -r cat when path; do
        case "$cat" in
            libdir|data|config) continue ;;
            licenses)
                # The spec is the directory. List the files inside it so
                # the sweep does not skip the directory and leave the tree.
                if [[ -d "$path" && ! -L "$path" ]]; then
                    while IFS= read -r -d '' lic_file; do
                        resolved=""
                        if resolved="$(confine_file "$lic_file")"; then
                            REMOVE_FILES+=("$resolved")
                        fi
                    done < <(find -P "$path" \( -type f -o -type l \) -print0)
                fi
                continue
                ;;
        esac
        [[ "$when" == "always" ]] || continue
        resolved=""
        if resolved="$(confine_file "$path")"; then
            REMOVE_FILES+=("$resolved")
        fi
    done < <(expanded_install_paths "$HOME" "$PREFIX" always)
    info "No install manifest at $MANIFEST."
    info "These are the files from the original install."
fi

if [[ ${#REMOVE_FILES[@]} -eq 0 ]]; then
    info "No installed files to remove."
else
    info "These files will be removed:"
    for f in "${REMOVE_FILES[@]}"; do
        printf '  %s\n' "$f" >&2
    done
    if [[ $ASSUME_YES -eq 0 ]]; then
        reply=""
        printf '%b' "${YLW}[uninstall]${NC} Remove these files? [y/N] " >&2
        IFS= read -r reply || reply=""
        case "$reply" in
            [yY]*) ;;
            *)
                info "Uninstall cancelled. Nothing was removed."
                exit 0
                ;;
        esac
    fi
fi

disable_user_units

removed=0
declare -a REMOVED_PATHS=()
for idx in "${!REMOVE_FILES[@]}"; do
    f="${REMOVE_FILES[$idx]}"
    if [[ ! -e "$f" && ! -L "$f" ]]; then
        continue
    fi
    if ! parents_are_real "$f"; then
        SKIPPED_FILES+=("$f")
        continue
    fi
    # Settings stay unless --purge removes the settings folder later.
    if [[ "$(basename "$f")" == "config.toml" ]]; then
        continue
    fi
    if [[ "$f" == "$DATA_DIR" || "$f" == "$CONFIG_DIR" || "$f" == "/" || "$f" == "$HOME" ]]; then
        warn "not removing $f (saved games stay unless --purge)"
        continue
    fi
    if [[ -d "$f" && ! -L "$f" ]]; then
        warn "not removing directory $f (only listed files are unlinked here)"
        continue
    fi
    if ! rm -f -- "$f"; then
        left_text=""
        for rest in "${REMOVE_FILES[@]:$idx}"; do
            if [[ -n "$left_text" ]]; then
                left_text="$left_text, $rest"
            else
                left_text="$rest"
            fi
        done
        removed_text=""
        for done_path in "${REMOVED_PATHS[@]}"; do
            if [[ -n "$removed_text" ]]; then
                removed_text="$removed_text, $done_path"
            else
                removed_text="$done_path"
            fi
        done
        if [[ -z "$removed_text" ]]; then
            error "Uninstall stopped. Nothing was removed. Still there: $left_text."
        else
            error "Uninstall stopped. Removed $removed_text. Still there: $left_text."
        fi
        exit 1
    fi
    REMOVED_PATHS+=("$f")
    removed=$((removed + 1))
done

join_paths() {
    local text="" item
    if [[ $# -eq 0 ]]; then
        printf 'nothing'
        return 0
    fi
    for item in "$@"; do
        if [[ -n "$text" ]]; then
            text="$text, $item"
        else
            text="$item"
        fi
    done
    printf '%s' "$text"
}

# An update that bundled libtesseract.so.5 deletes libtesseract.so.4.
# If that file is still here and the manifest no longer lists it, remove
# it anyway so uninstall does not leave the old library in the OCR dir.
remove_leftover_tesseract4() {
    local ocr="$LIB_DIR/ocr" old resolved
    [[ -d "$ocr" && ! -L "$ocr" ]] || return 0
    shopt -s nullglob
    for old in "$ocr"/libtesseract.so.4 "$ocr"/libtesseract.so.4.*; do
        [[ -e "$old" || -L "$old" ]] || continue
        resolved=""
        if ! resolved="$(confine_file "$old")"; then
            warn "not removing $old (outside your home folder and the install folder)"
            continue
        fi
        rm -f -- "$resolved"
        info "Removed leftover Tesseract 4 library $resolved"
    done
    shopt -u nullglob
}

if [[ ${#SKIPPED_FILES[@]} -gt 0 ]]; then
    left_text="$(join_paths "${SKIPPED_FILES[@]}")"
    if [[ ${#REMOVED_PATHS[@]} -eq 0 ]]; then
        error "Uninstall stopped. Nothing was removed. Still there: $left_text."
    else
        removed_text="$(join_paths "${REMOVED_PATHS[@]}")"
        error "Uninstall stopped. Removed $removed_text. Still there: $left_text."
    fi
    exit 1
fi
info "Removed $removed installed file(s)."
remove_leftover_tesseract4

# A cancelled install, or one SIGKILL cut off, can leave the load-check
# stage (a full extra copy of the binaries and libs) and the hidden
# previous binaries. They are not on the manifest. Remove those exact
# names when they resolve under the home folder or the install folder.
# A symlink is unlinked and not followed.
remove_updater_leftovers() {
    local bin_dir stage hold resolved
    bin_dir="$(dirname -- "$GUI_BIN")"
    stage="$(dirname -- "$LIB_DIR")/.scuffed-stat-tracker-smoke"
    if [[ -e "$stage" || -L "$stage" ]]; then
        resolved=""
        if resolved="$(confine_file "$stage")" && [[ -n "$resolved" ]]; then
            if [[ -L "$resolved" ]]; then
                rm -f -- "$resolved"
            else
                rm -rf -- "$resolved"
            fi
            info "Removed leftover load-check stage $resolved"
        else
            warn "not removing $stage (outside your home folder and the install folder)"
        fi
    fi
    for hold in "$bin_dir/.scuffed-stat-tracker.previous" \
        "$bin_dir/.stat-tracker-gui.previous"; do
        [[ -e "$hold" || -L "$hold" ]] || continue
        resolved=""
        if ! resolved="$(confine_file "$hold")" || [[ -z "$resolved" ]]; then
            warn "not removing $hold (outside your home folder and the install folder)"
            continue
        fi
        if [[ -d "$resolved" && ! -L "$resolved" ]]; then
            warn "not removing $resolved (a directory, not a saved binary)"
            continue
        fi
        rm -f -- "$resolved"
        info "Removed leftover previous binary $resolved"
    done
}
remove_updater_leftovers

if [[ -d "$LIB_DIR" && ! -L "$LIB_DIR" ]] && parents_are_real "$LIB_DIR"; then
    find -P "$LIB_DIR" -depth -type d -exec rmdir {} \; 2>/dev/null || true
fi
# License texts are files on the manifest (or, with no manifest, the files
# listed above). rmdir only empty directories, so a file we did not list stays.
if [[ -d "$LICENSE_DIR" && ! -L "$LICENSE_DIR" ]] && parents_are_real "$LICENSE_DIR"; then
    find -P "$LICENSE_DIR" -depth -type d -exec rmdir {} \; 2>/dev/null || true
fi
license_parent="$(dirname "$LICENSE_DIR")"
if [[ -d "$license_parent" && ! -L "$license_parent" \
    && "$(basename "$license_parent")" == "licenses" ]]; then
    rmdir -- "$license_parent" 2>/dev/null || true
fi

if [[ -x "$SYSTEMCTL_BIN" ]] || command -v "$SYSTEMCTL_BIN" >/dev/null 2>&1; then
    "$SYSTEMCTL_BIN" --user daemon-reload >/dev/null 2>&1 || true
fi
DESKTOP_DIR="$(dirname "$(require_path "desktop entry" desktop scuffed-stat-tracker.desktop)")"
if command -v update-desktop-database >/dev/null 2>&1; then
    update-desktop-database "$DESKTOP_DIR" 2>/dev/null || true
fi

# The crops of your own in-game name (`reader = "new"` keeps them to find
# your row) and the hero portrait pictures the HUD hero reader learns never
# outlive the program: they go with or without --purge. A link on the way
# is not followed. Other files in private/ stay.
# Usage: remove_private_folder DATA_DIR NAME DONE_MESSAGE
remove_private_folder() {
    local d="$1" name="$2" done_msg="$3" private seed resolved
    private="$d/private"
    seed="$private/$name"
    [[ -e "$seed" || -L "$seed" ]] || return 0
    if [[ -L "$d" || -L "$private" || -L "$seed" || ! -d "$seed" ]]; then
        warn "not removing $seed (a link, not a folder; delete it by hand)"
        return 0
    fi
    resolved=""
    if ! resolved="$(confine_file "$seed")"; then
        warn "not removing $seed (outside your home folder and the install folder; delete it by hand)"
        return 0
    fi
    # A failure here must not stop the uninstall before --purge runs.
    if ! rm -rf -- "$resolved"; then
        warn "could not remove $seed (delete it by hand)"
        return 0
    fi
    rmdir -- "$(dirname "$resolved")" 2>/dev/null || true
    info "$done_msg"
}
remove_private_folder "$DATA_DIR" own-name "Removed the saved crops of your own name."
remove_private_folder "$DATA_DIR" hud-own-hero "Removed the saved hero portrait pictures."

if [[ $PURGE -eq 0 && $ASSUME_YES -eq 0 && -t 0 && -t 2 ]]; then
    reply=""
    printf '%b' "${YLW}[uninstall]${NC} Also delete local data ($DATA_DIR: games database, debug crops, training crops waiting to be sent, logs, screen-share permission) and config ($CONFIG_DIR, including the sync token)? [y/N] " >&2
    IFS= read -r reply || reply=""
    case "$reply" in
        [yY]*) PURGE=1 ;;
    esac
fi

# Direct children the tracker writes. Other names in the folder stay.
# The same names as DATA_FILES in crates/stat-tracker-core/src/data_files.rs;
# a test in the desktop app fails when the two lists differ.
# templates and templates-kept are deliberately not listed: templates-kept
# holds pack folders the member placed or edited by hand, which pack sync
# moved aside instead of deleting. Do not add either name here.
tracker_data_name() {
    case "$1" in
        stats.surrealkv|vacuum.tmp|vacuum.last-size|vacuum.swap|stats.owner|\
        live_snapshot.json|live_snapshot.json.tmp|matches.jsonl|matches.jsonl.tmp|\
        commands|active_game.json|active_game.json.tmp|stat_reads.json|stat_reads.json.tmp|\
        pregame_open_game.json|pregame_open_game.json.tmp|\
        queue_title_held.json|queue_title_held.json.tmp|\
        pregame-summary.log|pregame-summary.log.tmp|\
        report-kit|debug|shadow|mouse-summaries|mouse_status.json|\
        daemon.log|daemon.log.1|training_crops|\
        companion_game.json|companion_game.json.tmp|\
        companion_hud_hero.json|companion_hud_hero.json.tmp|\
        companion_lock_session.json|companion_lock_session.json.tmp|\
        companion_page.json|companion_page.json.*|companion.pid|companion_toggle|\
        companion_next|companion_prev|companion_safe|\
        ui_state.json|seasons.json|show_window|quit_window|\
        scuffed-stat-tracker-gui.lock|update-install.log|\
        daemon.pid|tracker.sock|run.marker|run.marker.tmp|last_crash.marker|\
        perf.log|perf.log.1|ocr_switch.json|ocr_switch.json.tmp|\
        sync_auth.json|sync_auth.json.tmp|kwin_focus.js|.write-probe|\
        screencast-restore-token|screencast-restore-token.tmp|\
        screencast-restore-token-window|screencast-restore-token-window.tmp|\
        portraits|tessdata|vision-size-asks.json|\
        vision-size-asks.json.unreadable-*|.vision-size-asks.json.*|\
        stats.surrealkv.pre-*)
            return 0
            ;;
    esac
    return 1
}

broad_saved_folder() {
    local base
    base="$(basename "$1")"
    case "$base" in
        Documents|Games|Desktop|Downloads|Music|Pictures|Videos|Public|Templates|config)
            return 0
            ;;
    esac
    [[ "$1" == "$HOME" || "$1" == "/" ]]
}

# True when $2 is $1 or a child of $1.
dir_contains() {
    [[ -n "$1" && ( "$2" == "$1" || "$2" == "$1"/* ) ]]
}

# What --purge could not delete. A link is not followed, so it stays too.
# The purge goes on, and the end names these.
declare -a PURGE_LEFT=()

# Remove tracker files inside $1. Leave the folder when it holds the install
# folder, the settings folder, or any other files.
purge_saved_games() {
    local d="$1" child name
    case "$d" in
        /|""|"$HOME")
            warn "not deleting $d"
            return 0
            ;;
    esac
    if [[ -L "$d" ]]; then
        PURGE_LEFT+=("$d")
        return 0
    fi
    if [[ ! -d "$d" ]]; then
        return 0
    fi
    resolved=""
    if ! resolved="$(confine_file "$d")"; then
        warn "not deleting $d (outside your home folder and the install folder)"
        return 0
    fi
    d="$resolved"
    shopt -s nullglob dotglob
    for child in "$d"/*; do
        name="$(basename "$child")"
        [[ "$name" == "." || "$name" == ".." ]] && continue
        tracker_data_name "$name" || continue
        if [[ -L "$child" ]] || ! rm -rf -- "$child"; then
            PURGE_LEFT+=("$child")
        fi
    done
    shopt -u nullglob dotglob
    if dir_contains "$d" "$PREFIX" || dir_contains "$d" "$CONFIG_DIR" || broad_saved_folder "$d"; then
        return 0
    fi
    rmdir "$d" 2>/dev/null || true
}

purge_settings() {
    local d="$1"
    if [[ -L "$d" ]]; then
        PURGE_LEFT+=("$d")
        return 0
    fi
    if [[ ! -d "$d" ]]; then
        return 0
    fi
    resolved=""
    if ! resolved="$(confine_file "$d")"; then
        warn "not deleting $d (outside your home folder and the install folder)"
        return 0
    fi
    d="$resolved"
    local name
    for name in config.toml session.env; do
        if [[ -f "$d/$name" && ! -L "$d/$name" ]]; then
            rm -f -- "$d/$name"
        fi
    done
    rmdir "$d" 2>/dev/null || true
}

if [[ $PURGE -eq 1 ]]; then
    purge_saved_games "$DATA_DIR"
    if [[ "$CONFIG_DIR" != "$DATA_DIR" ]]; then
        purge_settings "$CONFIG_DIR"
    fi
    if [[ ${#PURGE_LEFT[@]} -gt 0 ]]; then
        error "Uninstalled, but some of the tracker's data could not be deleted. Still there: $(join_paths "${PURGE_LEFT[@]}")."
        exit 1
    fi
    info "Deleted the tracker's saved games and settings."
else
    info "Kept local data ($DATA_DIR) and config ($CONFIG_DIR)."
fi

info "Uninstall complete."
