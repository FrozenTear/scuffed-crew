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
# folder or the install folder, is left alone. A path behind a link is left
# too: the rest still goes, and the end names what is left. An older install
# with no record shows the original files and asks first. Settings stay
# unless --purge. The file list is shown, and removal waits for a yes,
# unless --yes is set.
#
# Another install the tracker service starts keeps its service, its menu
# entry, the reading models and the saved pictures.
#
# If a system package owns this copy, the remove command is printed and
# nothing is deleted.
#
# Env (must match install time):
#   PREFIX        default ~/.local
#   HOME
#   SCUFFED_SYSTEMCTL   stand-in for systemctl
#   SCUFFED_PROC_ROOT, SCUFFED_SYSTEM_UNIT_DIRS   stand-ins for tests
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
PROC_ROOT="${SCUFFED_PROC_ROOT:-/proc}"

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
DAEMON_BIN="$(require_path "tracker binary" bin scuffed-stat-tracker)"
LIB_DIR="$(require_path "library directory" libdir scuffed-stat-tracker)"
LICENSE_DIR="$(require_path "license texts" licenses scuffed-stat-tracker)"
DEFAULT_DATA_DIR="$(require_path "data directory" data scuffed-stat-tracker)"
MODEL_DIR="$DEFAULT_DATA_DIR/tessdata"
declare -a SETTINGS_DIRS=()
while IFS= read -r dir; do
    SETTINGS_DIRS+=("$dir")
done < <(settings_dirs "$HOME" "$PREFIX")
# The settings folder the tracker reads in this environment.
CONFIG_DIR="${SETTINGS_DIRS[0]}"
MANIFEST="$(require_path "install manifest" manifest install-manifest.txt)"

PURGE=0
ASSUME_YES=0
for arg in "$@"; do
    case "$arg" in
        --purge) PURGE=1 ;;
        --yes|-y) ASSUME_YES=1 ;;
        -h|--help)
            sed -n '2,33p' "${BASH_SOURCE[0]}" | sed 's/^# \{0,1\}//' >&2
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

# `data_dir` from the root table of config.toml, the folder the tracker uses.
# Returns 1 when the file does not set it, and 2 when it is set in a way
# this script cannot read: a guess could name the wrong folder.
data_dir_from_settings() {
    local cfg="$1" line raw="" value mark=$'\001' rest='[[:space:]]*(#.*)?$'
    local key_re='^[[:space:]]*("data_dir"|'"'data_dir'"'|data_dir)[[:space:]]*=[[:space:]]*(.*)$'
    [[ -e "$cfg" ]] || return 1
    [[ -f "$cfg" && -r "$cfg" ]] || return 2
    while IFS= read -r line || [[ -n "$line" ]]; do
        [[ "$line" =~ ^[[:space:]]*\[ ]] && break
        if [[ "$line" =~ $key_re ]]; then
            raw="${BASH_REMATCH[2]}"
            break
        fi
    done < "$cfg"
    [[ -n "$raw" ]] || return 1
    local literal_re="^'([^']*)'$rest"
    local basic_re='^"(([^"\\]|\\["\\])*)"'"$rest"
    if [[ "$raw" =~ $literal_re ]]; then
        value="${BASH_REMATCH[1]}"
    elif [[ "$raw" =~ $basic_re ]]; then
        value="${BASH_REMATCH[1]}"
        value="${value//\\\\/"$mark"}"
        value="${value//\\\"/\"}"
        value="${value//"$mark"/\\}"
    else
        return 2
    fi
    while [[ "$value" == */ && "$value" != / ]]; do
        value="${value%/}"
    done
    [[ "$value" == /* ]] || return 2
    printf '%s\n' "$value"
}

# Add $2 to the array named $1, once.
add_folder() {
    local -n folders="$1"
    local have
    for have in "${folders[@]}"; do
        [[ "$have" != "$2" ]] || return 0
    done
    folders+=("$2")
}

# The saved-games folders. Read here, before --purge can delete the settings.
# Each settings folder can name its own: config.toml of a terminal with
# XDG_CONFIG_HOME, and the one of a service without it. A config.toml that
# names none means the drop-in, then the default. The tracker follows
# XDG_DATA_HOME for the default, a service without that variable does not.
declare -a DEFAULT_DIRS=() DATA_DIRS=() KNOWN_DIRS=()
if [[ "${XDG_DATA_HOME:-}" == /* && -d "${XDG_DATA_HOME%/}/scuffed-stat-tracker" ]]; then
    add_folder DEFAULT_DIRS "${XDG_DATA_HOME%/}/scuffed-stat-tracker"
fi
add_folder DEFAULT_DIRS "$DEFAULT_DATA_DIR"
# Every folder a tracker may use, also those the settings do not name.
KNOWN_DIRS=("${DEFAULT_DIRS[@]}")
DROPIN="$(require_path "data dir drop-in" dropin data-dir.conf)"
if custom="$(data_dir_from_dropin "$DROPIN")"; then
    DEFAULT_DIRS=("$custom")
    add_folder KNOWN_DIRS "$custom"
fi
# Set to the settings file when its data_dir cannot be read.
UNREAD_SETTINGS=""
use_default=0
for dir in "${SETTINGS_DIRS[@]}"; do
    status=0
    custom="$(data_dir_from_settings "$dir/config.toml")" || status=$?
    if [[ $status -eq 0 ]]; then
        add_folder DATA_DIRS "$custom"
        add_folder KNOWN_DIRS "$custom"
    elif [[ $status -eq 2 ]]; then
        UNREAD_SETTINGS="${UNREAD_SETTINGS:-$dir/config.toml}"
    elif [[ -e "$dir/config.toml" ]]; then
        use_default=1
    fi
done
if [[ $use_default -eq 1 || ${#DATA_DIRS[@]} -eq 0 ]]; then
    for dir in "${DEFAULT_DIRS[@]}"; do
        add_folder DATA_DIRS "$dir"
    done
fi

# Another tracker install a user service names. It uses the same saved games
# and settings, so files the two share stay.
OTHER_INSTALL="$(other_install_program "$HOME" "$DAEMON_BIN")" || OTHER_INSTALL=""
# 1 when the user service in use starts that other install.
SERVICE_IS_OTHERS=0
if program="$(service_program "$HOME")" && is_another_program "$program" "$DAEMON_BIN"; then
    SERVICE_IS_OTHERS=1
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
    if [[ $SERVICE_IS_OTHERS -eq 1 ]]; then
        info "The tracker service starts $OTHER_INSTALL, so it stays as it is."
        return 0
    fi
    # No systemd: no service to stop. refuse_while_running looks for a
    # tracker the app started.
    if [[ ! -x "$SYSTEMCTL_BIN" ]] && ! command -v "$SYSTEMCTL_BIN" >/dev/null 2>&1; then
        return 0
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

# The program of the live tracker that daemon.pid in $1 names, the way the app
# checks it (proc_id.rs): the process runs the tracker program, and it
# started when the file says. Fails when no tracker runs.
running_tracker() {
    local file="$1/daemon.pid" pid="" started="" proc program="" stat="" comm=""
    local -a fields=()
    [[ -f "$file" && -r "$file" ]] || return 1
    {
        IFS= read -r pid || true
        IFS= read -r started || true
    } < "$file"
    pid="${pid//[[:space:]]/}"
    started="${started//[[:space:]]/}"
    [[ "$pid" =~ ^[0-9]+$ ]] || return 1
    proc="$PROC_ROOT/$pid"
    [[ -d "$proc" ]] || return 1
    # After the last ")": the state, and the start time 19 fields on.
    stat="$(cat "$proc/stat" 2>/dev/null)" || return 1
    read -r -a fields <<< "${stat##*)}"
    [[ "${fields[0]:-}" != Z ]] || return 1
    if [[ "$started" =~ ^[0-9]+$ && "${fields[19]:-}" != "$started" ]]; then
        return 1
    fi
    program="$(readlink -- "$proc/exe" 2>/dev/null)" || program=""
    program="${program% (deleted)}"
    if [[ -z "$program" ]]; then
        IFS= read -r -d '' program 2>/dev/null < "$proc/cmdline" || true
    fi
    if [[ -n "$program" ]]; then
        [[ "${program##*/}" == scuffed-stat-tracker ]] || return 1
    else
        comm="$(cat "$proc/comm" 2>/dev/null)" || return 1
        [[ "$comm" == scuffed-stat-tr ]] || return 1
    fi
    printf '%s\n' "$program"
}

# True when a tracker runs from one of the saved-games folders.
any_tracker_running() {
    local dir
    for dir in "${KNOWN_DIRS[@]}"; do
        if running_tracker "$dir" >/dev/null; then
            return 0
        fi
    done
    return 1
}

# A tracker the app started is not stopped by the service. Remove nothing
# under it. Another install's own tracker may run on: its files stay.
refuse_while_running() {
    local dir program
    for dir in "${KNOWN_DIRS[@]}"; do
        program="$(running_tracker "$dir")" || continue
        if [[ $PURGE -eq 0 && -n "$OTHER_INSTALL" ]] && is_another_program "$program" "$DAEMON_BIN"; then
            continue
        fi
        error "Open the app, stop the tracker there, and run this again."
        error "The tracker is still running. Nothing was removed."
        exit 1
    done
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
# Files and folders that stay although they are the tracker's: behind a
# link, or not deletable. The uninstall goes on and the end names them.
declare -a LEFT=()
declare -a SHARED_FILES=()

# True when $1 belongs to the other install, or is used by it.
is_for_other_install() {
    local path="$1" program
    [[ -n "$OTHER_INSTALL" ]] || return 1
    case "$path" in
        "$MODEL_DIR"/*) return 0 ;;
        "$HOME/.config/systemd/user"/*) [[ $SERVICE_IS_OTHERS -eq 1 ]]; return ;;
        */scuffed-stat-tracker.desktop)
            program="$(program_in_file "$path" Exec "$HOME")" || return 1
            is_another_program "$program" "$GUI_BIN"
            return
            ;;
    esac
    return 1
}

# Sort one installed path into the lists above.
plan_removal() {
    local path="$1" resolved=""
    if is_for_other_install "$path"; then
        if [[ -e "$path" || -L "$path" ]]; then
            SHARED_FILES+=("$path")
        fi
    elif resolved="$(confine_file "$path")"; then
        REMOVE_FILES+=("$resolved")
    elif parents_are_real "$path"; then
        # A folder on the way that is gone holds nothing to remove.
        if [[ -e "$path" || -L "$path" ]]; then
            warn "not removing $path (outside your home folder and the install folder)"
        fi
    elif [[ -e "$path" || -L "$path" ]]; then
        LEFT+=("$path")
    fi
}
if [[ -f "$MANIFEST" ]]; then
    while IFS= read -r line || [[ -n "$line" ]]; do
        line="${line#"${line%%[![:space:]]*}"}"
        line="${line%"${line##*[![:space:]]}"}"
        [[ -n "$line" ]] || continue
        [[ "$line" == /* ]] || continue
        plan_removal "$line"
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
                        plan_removal "$lic_file"
                    done < <(find -P "$path" \( -type f -o -type l \) -print0)
                fi
                continue
                ;;
        esac
        [[ "$when" == "always" ]] || continue
        plan_removal "$path"
    done < <(expanded_install_paths "$HOME" "$PREFIX" always)
    info "No install manifest at $MANIFEST."
    info "These are the files from the original install."
fi

if [[ ${#LEFT[@]} -gt 0 ]]; then
    warn "These files stay, because a folder on the way to them is a link:"
    printf '  %s\n' "${LEFT[@]}" >&2
fi
if [[ -n "$OTHER_INSTALL" ]]; then
    warn "Another install of the tracker is on this computer: $OTHER_INSTALL"
    warn "It uses the same saved games and settings."
    if [[ ${#SHARED_FILES[@]} -gt 0 ]]; then
        warn "These files stay for it:"
        printf '  %s\n' "${SHARED_FILES[@]}" >&2
    fi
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
refuse_while_running

removed=0
declare -a REMOVED_PATHS=()
for idx in "${!REMOVE_FILES[@]}"; do
    f="${REMOVE_FILES[$idx]}"
    if [[ ! -e "$f" && ! -L "$f" ]]; then
        continue
    fi
    if ! parents_are_real "$f"; then
        LEFT+=("$f")
        continue
    fi
    # Settings stay unless --purge removes the settings folder later.
    if [[ "$(basename "$f")" == "config.toml" ]]; then
        continue
    fi
    if [[ "$f" == "$DEFAULT_DATA_DIR" || "$f" == "$CONFIG_DIR" || "$f" == "/" || "$f" == "$HOME" ]]; then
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

# Delete $1 and say $2, or keep its name for the end. A link is unlinked.
# A folder goes only with -r as $3.
remove_or_keep() {
    if rm -f ${3:+"$3"} -- "$1"; then
        info "$2"
    else
        LEFT+=("$1")
    fi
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
        remove_or_keep "$resolved" "Removed leftover Tesseract 4 library $resolved"
    done
    shopt -u nullglob
}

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
            remove_or_keep "$resolved" "Removed leftover load-check stage $resolved" -r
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
        remove_or_keep "$resolved" "Removed leftover previous binary $resolved"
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
# outlive the program: they go with or without --purge. Another install
# still uses them, so then only --purge takes them. A link on the way is not
# followed. Other files in private/ stay.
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
remove_private_folders() {
    local dir
    for dir in "${DATA_DIRS[@]}"; do
        remove_private_folder "$dir" own-name "Removed the saved crops of your own name."
        remove_private_folder "$dir" hud-own-hero "Removed the saved hero portrait pictures."
    done
}
if [[ -n "$UNREAD_SETTINGS" ]]; then
    warn "Could not read data_dir in $UNREAD_SETTINGS."
    warn "If your saved-games folder has private/own-name or private/hud-own-hero, delete them by hand."
elif [[ -z "$OTHER_INSTALL" ]]; then
    remove_private_folders
fi

if [[ $PURGE -eq 0 && $ASSUME_YES -eq 0 && -t 0 && -t 2 ]]; then
    reply=""
    printf '%b' "${YLW}[uninstall]${NC} Also delete local data ($(join_paths "${DATA_DIRS[@]}"): games database, debug crops, training crops waiting to be sent, logs, screen-share permission) and config ($(join_paths "${SETTINGS_DIRS[@]}"), including the sync token)? [y/N] " >&2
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
        ui_state.json|ui_state.json.tmp|seasons.json|seasons.json.tmp|\
        show_window|quit_window|\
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

# Folders above with a common name, and what the tracker writes in them.
# In a saved-games folder shared with other things only these go. The same
# lists as COMMON_FOLDERS in data_files.rs; the same test compares them.
common_folder_children() {
    case "$1" in
        commands) printf '%s\n' 'cmd_*.json' 'cmd_*.json.tmp' ;;
        debug)
            printf '%s\n' 'accepted' 'rejected' 'mapmiss' 'mapcrops' 'poll' \
                'pregame' 'portal-compare' 'unrecorded_games.jsonl' \
                'removed_kits.jsonl' 'crop.png' 'preprocessed.png' 'row_*.png' \
                '00_original.png' '01_hsv_masked.png' '02_grayscale.png' \
                '03_sauvola_binary.png' '04_final.png' '01_grayscale.png' \
                '02_contrast_enhanced.png' '04_morphological_close.png'
            ;;
        shadow)
            printf '%s\n' 'digits.jsonl' 'digits.jsonl.1' 'heroes.jsonl' 'heroes.jsonl.1'
            ;;
        portraits) printf '%s\n' '.seed-geometry' ;;
        tessdata) ;;
        *) return 1 ;;
    esac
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

# Delete one entry of the saved-games folder. A link is not followed.
purge_entry() {
    if [[ -L "$1" ]] || ! rm -rf -- "$1"; then
        LEFT+=("$1")
    else
        purged=$((purged + 1))
    fi
}

# Delete the tracker's files in $1, a folder whose name is a common one.
purge_common_folder() {
    local folder="$1" patterns="$2" pattern file
    while IFS= read -r pattern; do
        [[ -n "$pattern" ]] || continue
        # shellcheck disable=SC2231 # the pattern is one of the list above
        for file in "$folder"/$pattern; do
            if [[ -e "$file" || -L "$file" ]]; then
                purge_entry "$file"
            fi
        done
    done <<< "$patterns"
    if ! rmdir -- "$folder" 2>/dev/null; then
        info "Kept $folder: it holds files that may not be the tracker's."
    fi
}

# True when one of the settings folders is $1 or in it.
holds_settings() {
    local dir
    for dir in "${SETTINGS_DIRS[@]}"; do
        if dir_contains "$1" "$dir"; then
            return 0
        fi
    done
    return 1
}

# Remove tracker files inside $1, and say what was done. Leave the folder
# when it holds the install folder, the settings folder, or any other files.
purge_saved_games() {
    local d="$1" child name patterns resolved="" purged=0 games=0
    case "$d" in
        /|""|"$HOME")
            warn "Kept the saved games: $d is not a folder of its own."
            return 0
            ;;
    esac
    if [[ -L "$d" ]]; then
        LEFT+=("$d")
        return 0
    fi
    if [[ ! -d "$d" ]]; then
        info "No saved games to delete: there is no folder $d."
        return 0
    fi
    if ! resolved="$(confine_file "$d")"; then
        if parents_are_real "$d"; then
            warn "Kept the saved games in $d (outside your home folder and the install folder)."
        else
            LEFT+=("$d")
        fi
        return 0
    fi
    d="$resolved"
    shopt -s nullglob dotglob
    for child in "$d"/*; do
        name="$(basename "$child")"
        [[ "$name" == "." || "$name" == ".." ]] && continue
        tracker_data_name "$name" || continue
        # A folder named after the tracker is not shared with other things.
        if [[ ! -L "$child" && -d "$child" && "$(basename "$d")" != "scuffed-stat-tracker" ]] \
            && patterns="$(common_folder_children "$name")"; then
            purge_common_folder "$child" "$patterns"
        else
            purge_entry "$child"
        fi
        # Reading models alone, as the installer leaves them, are no games.
        if [[ "$name" == stats.surrealkv && ! -e "$child" ]]; then
            games=1
        fi
    done
    shopt -u nullglob dotglob
    if [[ $games -eq 1 ]]; then
        info "Deleted the tracker's saved games in $d."
    elif [[ $purged -gt 0 ]]; then
        info "Deleted the tracker's files in $d. It had no saved games."
    else
        info "Found no saved games to delete in $d."
    fi
    if dir_contains "$d" "$PREFIX" || holds_settings "$d" || broad_saved_folder "$d"; then
        return 0
    fi
    rmdir "$d" 2>/dev/null || true
}

# Remove config.toml (with the sync token) and session.env in $1.
purge_settings() {
    local d="$1" name file resolved="" gone=0
    [[ -d "$d" || -L "$d" ]] || return 0
    resolved="$(confine_file "$d")" || resolved=""
    for name in config.toml session.env; do
        file="$d/$name"
        [[ -e "$file" || -L "$file" ]] || continue
        if [[ -L "$d" || -L "$file" || -z "$resolved" ]] || ! rm -f -- "$file"; then
            LEFT+=("$file")
        else
            gone=1
        fi
    done
    if [[ $gone -eq 1 ]]; then
        info "Deleted the settings in $d."
    fi
    if [[ -n "$resolved" && ! -L "$d" ]]; then
        rmdir "$d" 2>/dev/null || true
    fi
}

if [[ $PURGE -eq 1 ]]; then
    if [[ -n "$UNREAD_SETTINGS" ]]; then
        # The settings name the folder, so they stay with the games.
        LEFT+=("your saved games and settings (data_dir in $UNREAD_SETTINGS could not be read)")
    elif any_tracker_running; then
        # Only here when the question above turned --purge on.
        LEFT+=("your saved games and settings (a tracker is running)")
    else
        remove_private_folders
        for dir in "${DATA_DIRS[@]}"; do
            purge_saved_games "$dir"
        done
        for dir in "${KNOWN_DIRS[@]}"; do
            if [[ -e "$dir/stats.surrealkv" && " ${DATA_DIRS[*]} " != *" $dir "* ]]; then
                info "Kept the saved games in $dir: the settings do not name that folder."
            fi
        done
        for dir in "${SETTINGS_DIRS[@]}"; do
            purge_settings "$dir"
        done
    fi
else
    info "Kept local data ($(join_paths "${DATA_DIRS[@]}")) and config ($(join_paths "${SETTINGS_DIRS[@]}"))."
fi

if [[ -n "$OTHER_INSTALL" && $SERVICE_IS_OTHERS -eq 0 ]]; then
    warn "$OTHER_INSTALL is still installed. To start it on login:"
    warn "  systemctl --user enable --now scuffed-stat-tracker.service"
fi
if [[ ${#LEFT[@]} -gt 0 ]]; then
    error "The uninstall could not delete everything. Still there: $(join_paths "${LEFT[@]}")."
    exit 1
fi
info "Uninstall complete."
