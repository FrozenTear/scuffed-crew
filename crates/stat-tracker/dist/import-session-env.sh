#!/usr/bin/env bash
# Push the graphical session's display variables into two places the
# stat-tracker user unit can actually see:
#
#   1. ~/.config/scuffed-stat-tracker/session.env
#      Loaded by scuffed-stat-tracker.service (EnvironmentFile=) every start.
#   2. The systemd user manager (`systemctl --user import-environment`),
#      so this login's other user units see the same values.
#
# Why both, and why not only an install-time import:
# `graphical-session.target` does not import WAYLAND_DISPLAY or DISPLAY.
# GNOME and KDE do that themselves; Sway and Hyprland do not. An import
# done at install time dies when the user manager restarts (logout, reboot,
# daemon-reexec), and the socket name (wayland-1 vs wayland-2) changes
# when the compositor does. This script runs as a oneshot before every
# daemon start and re-reads the compositor.
#
# Resolution order for each of WAYLAND_DISPLAY, DISPLAY, XDG_CURRENT_DESKTOP,
# XDG_SESSION_TYPE:
#   1. Environ of a same-user compositor process (/proc/<pid>/environ).
#      Sway and Hyprland are preferred over Xorg/Xwayland so a nested X
#      server cannot hide the Wayland socket. A stale value inherited from
#      the user manager does not win when a compositor is visible.
#      WAYLAND_DISPLAY is usually not in there: a compositor picks its
#      socket after it started. Then it is the wayland-N socket in
#      $XDG_RUNTIME_DIR whose lock file that process holds a lock on. A
#      display some other process in the list was started with goes first:
#      a compositor that only serves a remote desktop has a socket too.
#   2. This process's own environment, for a variable no compositor had.
#      That is the install-from-a-graphical-terminal path, and the path
#      used when /proc cannot be read.
#   3. For WAYLAND_DISPLAY, when 1 and 2 gave no display: the socket of a
#      compositor whose environ was refused. Last, because without its
#      environ it could also be a nested one, a window in the session.
#
# The kernel refuses a compositor's environ in two cases, and one line in
# the log says so. The compositor can carry a file capability (some
# distributions give labwc cap_sys_nice). And from inside a user namespace
# every read is refused, even for the same user, while `test -r` still says
# yes. So the oneshot unit must not set an option that makes a namespace
# (see its comments).
#
# What happens to an existing session.env. The file always describes one
# login; old and new values are never mixed in it:
#   - A display (WAYLAND_DISPLAY or DISPLAY) was found: the file is
#     rewritten with only the values found now. A variable that was not
#     found is dropped, so an X11 login does not keep the WAYLAND_DISPLAY
#     of an earlier Wayland login.
#   - No display was found, and the old file has one: the old file is kept
#     as it is. It can be stale, but starting without a display records
#     nothing for certain. It is not kept when this login is known to be
#     of the other kind: on X11 a file with a WAYLAND_DISPLAY or the type
#     wayland, on Wayland a file with the type x11 or with only a DISPLAY
#     and no type. This login is X11 when its session type says so, or when
#     an X server runs and no Wayland compositor does (startx from a text
#     console has the type tty).
#   - Nothing at all was found: an old file with any value is kept.
# Kept values are not imported into the user manager. They may belong to a
# login that has ended, and from there the next start would read them back
# as this login's own values. The daemon still reads them from the file.
#
# Values with whitespace, newlines, or shell metacharacters are dropped.
# Nothing is written into the unit file.
#
# Exit 0 when there is nothing safe to import or when systemctl cannot
# reach the user bus - the daemon must still start. The EnvironmentFile
# is written first; import-environment is best-effort and timed out so a
# stuck user bus cannot wedge the oneshot the daemon is ordered After=.
#
# Overrides (tests): SCUFFED_PROC_ROOT, SCUFFED_SYSTEMCTL, SCUFFED_SESSION_ENV_FILE,
# SCUFFED_SCAN_LIMIT_SECS.
set -euo pipefail

PROC_ROOT="${SCUFFED_PROC_ROOT:-/proc}"
SYSTEMCTL_BIN="${SCUFFED_SYSTEMCTL:-systemctl}"
SESSION_ENV_FILE="${SCUFFED_SESSION_ENV_FILE:-${HOME:-}/.config/scuffed-stat-tracker/session.env}"

# KDE_SESSION_VERSION lets the daemon tell Plasma 5 from 6 (screen-stream
# pausing is off on Plasma 5). Other desktops do not set it.
SESSION_VARS=(WAYLAND_DISPLAY DISPLAY XDG_CURRENT_DESKTOP XDG_SESSION_TYPE KDE_SESSION_VERSION)

# Highest priority first. Sway and Hyprland lead: they are the desktops
# that do not run `systemctl --user import-environment` on login.
# Xwayland is last so it only fills DISPLAY when the compositor has none.
COMPOSITOR_COMMS=(
    sway
    Hyprland
    hyprland
    labwc
    river
    wayfire
    niri
    cage
    gamescope
    gnome-shell
    kwin_wayland
    cosmic-comp
    weston
    mutter
    # X11 desktops: the session shell carries DISPLAY and the desktop name,
    # which the X server itself often does not (Mint Cinnamon, KDE on X11).
    plasmashell
    kwin_x11
    cinnamon
    Xorg
    X
    Xwayland
)

log() { echo "[session-env] $*" >&2 || true; }

valid_session_value() {
    local key="$1" val="$2"
    [[ -n "$val" ]] || return 1
    [[ ${#val} -le 256 ]] || return 1
    # One token. Reject newlines, quotes, spaces, and anything systemctl
    # or a unit file could split or expand. Key-specific patterns below
    # narrow this further (DISPLAY must look like :0, and so on).
    case "$val" in
        *[!A-Za-z0-9._@/+:-]*) return 1 ;;
    esac
    case "$key" in
        WAYLAND_DISPLAY)
            [[ "$val" =~ ^wayland-[0-9]+$ || "$val" =~ ^/[-._A-Za-z0-9/]+$ ]]
            ;;
        DISPLAY)
            [[ "$val" =~ ^(:[0-9]+(\.[0-9]+)?|[A-Za-z0-9._-]+:[0-9]+(\.[0-9]+)?|unix:[0-9]+(\.[0-9]+)?)$ ]]
            ;;
        XDG_CURRENT_DESKTOP)
            [[ "$val" =~ ^[A-Za-z0-9][A-Za-z0-9_.:-]*$ ]]
            ;;
        XDG_SESSION_TYPE)
            [[ "$val" == "wayland" || "$val" == "x11" || "$val" == "tty" || "$val" == "mir" || "$val" == "unspecified" ]]
            ;;
        KDE_SESSION_VERSION)
            [[ "$val" =~ ^[0-9]{1,3}$ ]]
            ;;
        *)
            return 1
            ;;
    esac
}

# Print valid KEY=VAL lines from a NUL-separated environ on stdin. The
# argument is its path, for messages.
read_environ() {
    local file="$1" kv key val
    while IFS= read -r -d '' kv || [[ -n "${kv:-}" ]]; do
        [[ -n "$kv" ]] || continue
        key="${kv%%=*}"
        [[ "$key" == "$kv" ]] && continue
        val="${kv#*=}"
        case "$key" in
            WAYLAND_DISPLAY|DISPLAY|XDG_CURRENT_DESKTOP|XDG_SESSION_TYPE|KDE_SESSION_VERSION)
                if valid_session_value "$key" "$val"; then
                    printf '%s=%s\n' "$key" "$val"
                else
                    log "ignoring invalid $key from $file"
                fi
                ;;
        esac
    done
}

declare -A FOUND=()
declare -A FOUND_NOTE=()
SCANNED=0
# Compositors whose environ could not be opened, for one log line, and the
# socket of the most preferred one that has one.
UNREADABLE=""
UNREADABLE_SOCKET=""
UNREADABLE_SOCKET_NOTE=""
# Set when an X server of this user runs and no Wayland compositor does.
X11_LOGIN=""

# Milliseconds since the epoch, without a command where bash has
# EPOCHREALTIME (5.0 and later, Mint 21 included).
now_ms() {
    if [[ -n "${EPOCHREALTIME:-}" ]]; then
        local t="${EPOCHREALTIME/[.,]/}"
        echo $((10#$t / 1000))
    else
        echo $((SECONDS * 1000))
    fi
}

# The scan gives up after this many seconds and leaves the rest to the
# process environment. It is one pass with no command per process, so on
# a normal desktop it takes well under a second.
SCAN_LIMIT_SECS="${SCUFFED_SCAN_LIMIT_SECS:-5}"

# Index of a compositor name in COMPOSITOR_COMMS.
declare -A COMM_RANK=()
for ((i = 0; i < ${#COMPOSITOR_COMMS[@]}; i++)); do
    COMM_RANK["${COMPOSITOR_COMMS[$i]}"]="$i"
done
unset i

# Set SOCKET to the wayland-N socket process $1 serves, or to nothing.
# libwayland holds a lock on the socket's .lock file for as long as the
# compositor runs, and /proc/locks names the process and the file's inode.
# It is readable for everyone, also where the compositor's own /proc files
# are not.
SOCKET=""
socket_of_pid() {
    local lock name inode locks=""
    local held="FLOCK +ADVISORY +WRITE +$1 +[0-9a-f]+:[0-9a-f]+"
    SOCKET=""
    # Not `read -d ''`, which would read this longer file byte by byte.
    [[ ! -r "$PROC_ROOT/locks" ]] || locks="$(< "$PROC_ROOT/locks")"
    [[ "$locks" =~ $held ]] || return 0
    for lock in "${XDG_RUNTIME_DIR:-/run/user/$EUID}"/wayland-*.lock; do
        name="${lock##*/}"
        name="${name%.lock}"
        [[ -e "$lock" ]] || continue
        valid_session_value WAYLAND_DISPLAY "$name" || continue
        inode="$(stat -c %i "$lock" 2>/dev/null)" || continue
        if [[ "$locks" =~ $held:$inode\  ]]; then
            SOCKET="$name"
            return 0
        fi
    done
}

scan_compositors() {
    local i comm pid_dir pid got line k v rank started environ_fd has_display
    local x_server="" wayland="" named="" own_socket="" own_socket_note=""
    # pids per rank, filled in one pass over the process table.
    local -a by_rank=()
    SCANNED=0
    started="$SECONDS"
    # One pass: read each process's comm once with the shell's own `read`
    # (no `stat` or `tr` per process), and keep only same-user processes
    # whose name is in COMPOSITOR_COMMS. A process that exits mid-scan, or
    # one this user cannot read, is skipped without a message. 0.5.0-rc.1
    # walked the whole table once per name, two commands per process, which
    # took about a minute on a busy niri desktop.
    for pid_dir in "$PROC_ROOT"/[0-9]*; do
        if ((SECONDS - started >= SCAN_LIMIT_SECS)); then
            log "compositor scan stopped after ${SCAN_LIMIT_SECS}s; using what it found"
            break
        fi
        pid="${pid_dir##*/}"
        [[ "$pid" =~ ^[0-9]+$ ]] || continue
        # Owned by this user (the effective uid, as `id -u` gives).
        [[ -O "$pid_dir" ]] || continue
        SCANNED=$((SCANNED + 1))
        got=""
        { IFS= read -r -d '' got || true; } 2>/dev/null < "$pid_dir/comm" || continue
        got="${got%%$'\n'*}"
        [[ -n "$got" ]] || continue
        rank="${COMM_RANK[$got]:-}"
        [[ -n "$rank" ]] || continue
        by_rank[rank]+=" $pid"
    done
    # Low priority first so a later (higher) match overwrites a key it has
    # and leaves keys it does not (Xwayland's DISPLAY under Sway).
    for ((i = ${#COMPOSITOR_COMMS[@]} - 1; i >= 0; i--)); do
        comm="${COMPOSITOR_COMMS[$i]}"
        for pid in ${by_rank[i]:-}; do
            pid_dir="$PROC_ROOT/$pid"
            case "$comm" in
                Xorg|X|kwin_x11) x_server=1 ;;
                gnome-shell|mutter|plasmashell|cinnamon) ;; # on either
                *) wayland=1 ;;
            esac
            # Only the open tells whether the kernel allows the read.
            if ! { exec {environ_fd}< "$pid_dir/environ"; } 2>/dev/null; then
                # Not a process that exited since the scan.
                [[ -e "$pid_dir/environ" ]] || continue
                UNREADABLE+="${UNREADABLE:+, }$comm (pid $pid)"
                socket_of_pid "$pid"
                if [[ -n "$SOCKET" ]]; then
                    UNREADABLE_SOCKET="$SOCKET"
                    UNREADABLE_SOCKET_NOTE="socket of compositor pid $pid ($comm)"
                fi
                continue
            fi
            has_display=""
            while IFS= read -r line; do
                [[ -n "$line" ]] || continue
                k="${line%%=*}"
                v="${line#*=}"
                case "$k" in WAYLAND_DISPLAY|DISPLAY) has_display=1 ;; esac
                # The desktop's own display. Not Xwayland's, which may
                # belong to any of the compositors, and not the DISPLAY of
                # a compositor that is a window inside this session.
                case "$comm $k" in
                    "Xwayland "*) ;;
                    *" WAYLAND_DISPLAY") named=1 ;;
                    "plasmashell DISPLAY"|"kwin_x11 DISPLAY"|"cinnamon DISPLAY") named=1 ;;
                    "Xorg DISPLAY"|"X DISPLAY") named=1 ;;
                esac
                FOUND["$k"]="$v"
                FOUND_NOTE["$k"]="compositor pid $pid ($comm)"
            done < <(read_environ "$pid_dir/environ" <&"$environ_fd")
            exec {environ_fd}<&-
            # One started with a display runs inside another session, so
            # its own socket is not the session's.
            [[ -z "$has_display" ]] || continue
            socket_of_pid "$pid"
            if [[ -n "$SOCKET" ]]; then
                own_socket="$SOCKET"
                own_socket_note="socket of compositor pid $pid ($comm)"
            fi
        done
    done
    if [[ -n "$own_socket" && -z "$named" ]]; then
        FOUND[WAYLAND_DISPLAY]="$own_socket"
        FOUND_NOTE[WAYLAND_DISPLAY]="$own_socket_note"
    fi
    [[ -z "$x_server" || -n "$wayland" ]] || X11_LOGIN=1
}

fill_from_process_env() {
    local key val
    for key in "${SESSION_VARS[@]}"; do
        [[ -n "${FOUND[$key]:-}" ]] && continue
        val="${!key:-}"
        if [[ -z "$val" ]]; then
            continue
        fi
        if valid_session_value "$key" "$val"; then
            FOUND["$key"]="$val"
            FOUND_NOTE["$key"]="process environment"
        else
            log "ignoring invalid $key from process environment"
        fi
    done
}

have_display() {
    [[ -n "${FOUND[WAYLAND_DISPLAY]:-}${FOUND[DISPLAY]:-}" ]]
}

# True when the existing file is worth more than what was found now. The
# rule is in the header.
keep_session_env_file() {
    local file="$1" line key val any="" old_wayland="" old_x11="" old_type="" type
    have_display && return 1
    [[ -f "$file" && -r "$file" ]] || return 1
    while IFS= read -r line || [[ -n "$line" ]]; do
        key="${line%%=*}"
        val="${line#*=}"
        valid_session_value "$key" "$val" || continue
        any=1
        case "$key" in
            WAYLAND_DISPLAY) old_wayland=1 ;;
            DISPLAY) old_x11=1 ;;
            XDG_SESSION_TYPE) old_type="$val" ;;
        esac
    done < "$file"
    type="${FOUND[XDG_SESSION_TYPE]:-}"
    [[ -z "$X11_LOGIN" ]] || type=x11
    case "$type" in
        x11)
            [[ -z "$old_wayland" && "$old_type" != wayland ]] || return 1
            ;;
        wayland)
            [[ "$old_type" != x11 ]] || return 1
            [[ -n "$old_wayland" || "$old_type" == wayland ]] || return 1
            ;;
    esac
    [[ -n "$old_wayland$old_x11" ]] || [[ -n "$any" && ${#FOUND[@]} -eq 0 ]]
}

write_session_env_file() {
    local file="$1" dir tmp key
    if [[ -z "$file" || "$file" == "/.config/scuffed-stat-tracker/session.env" ]]; then
        log "HOME is unset; not writing session.env"
        return 0
    fi
    dir="$(dirname "$file")"
    mkdir -p "$dir"
    tmp="$(mktemp "$dir/.session.env.XXXXXX")"
    {
        echo "# Generated by import-session-env.sh for scuffed-stat-tracker.service."
        echo "# Rewritten when the daemon starts. Do not edit."
        for key in "${SESSION_VARS[@]}"; do
            if [[ -n "${FOUND[$key]:-}" ]]; then
                printf '%s=%s\n' "$key" "${FOUND[$key]}"
            fi
        done
    } > "$tmp"
    chmod 600 "$tmp"
    mv -f "$tmp" "$file"
}

import_into_user_manager() {
    local -a args=()
    local key
    for key in "${SESSION_VARS[@]}"; do
        if [[ -n "${FOUND[$key]:-}" ]]; then
            export "$key=${FOUND[$key]}"
            args+=("$key")
        fi
    done
    if [[ ${#args[@]} -eq 0 ]]; then
        log "no session variables to import"
        log "From a terminal in the graphical session, run:"
        log "  systemctl --user import-environment ${SESSION_VARS[*]}"
        log "Or start the daemon after Sway/Hyprland is up; this oneshot retries."
        return 0
    fi
    if [[ ! -x "$SYSTEMCTL_BIN" ]] && ! command -v "$SYSTEMCTL_BIN" >/dev/null 2>&1; then
        log "systemctl not found ($SYSTEMCTL_BIN); session.env is still written"
        return 0
    fi
    # timeout so a user-manager D-Bus stall cannot block the daemon (After=).
    if command -v timeout >/dev/null 2>&1; then
        if ! timeout 5 "$SYSTEMCTL_BIN" --user import-environment "${args[@]}"; then
            log "systemctl --user import-environment failed; daemon still reads session.env"
            return 0
        fi
    elif ! "$SYSTEMCTL_BIN" --user import-environment "${args[@]}"; then
        log "systemctl --user import-environment failed; daemon still reads session.env"
        return 0
    fi
    log "imported into user manager: ${args[*]}"
}

main() {
    local key missing=() t0 source
    t0="$(now_ms)"
    scan_compositors
    fill_from_process_env
    if [[ -n "$UNREADABLE_SOCKET" ]] && ! have_display; then
        FOUND[WAYLAND_DISPLAY]="$UNREADABLE_SOCKET"
        FOUND_NOTE[WAYLAND_DISPLAY]="$UNREADABLE_SOCKET_NOTE"
    fi
    # One line for QA: where the session came from and how long it took.
    source="${FOUND_NOTE[WAYLAND_DISPLAY]:-${FOUND_NOTE[DISPLAY]:-none}}"
    log "session source: $source; scanned $SCANNED processes in $(($(now_ms) - t0)) ms"
    if [[ -n "$UNREADABLE" ]]; then
        log "not allowed to read the environment of $UNREADABLE: it has extra rights, or this runs in a sandbox"
    fi
    for key in "${SESSION_VARS[@]}"; do
        if [[ -n "${FOUND[$key]:-}" ]]; then
            log "$key=${FOUND[$key]} (${FOUND_NOTE[$key]})"
        elif [[ "$key" != KDE_SESSION_VERSION ]]; then
            missing+=("$key")
        fi
    done
    if [[ ${#missing[@]} -gt 0 ]]; then
        log "not found: ${missing[*]}"
    fi
    if keep_session_env_file "$SESSION_ENV_FILE"; then
        log "found no display; kept $SESSION_ENV_FILE from an earlier start"
    else
        write_session_env_file "$SESSION_ENV_FILE"
        log "wrote $SESSION_ENV_FILE"
    fi
    import_into_user_manager
}

main "$@"
