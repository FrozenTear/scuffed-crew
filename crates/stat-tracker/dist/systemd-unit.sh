# Sourced by the stat-tracker installers. Rewrites systemd user units so
# ExecStart is the absolute installed path (PREFIX), not the template's
# %h/.local/bin placeholder.
#
# Do not execute this file.

if [[ "${BASH_SOURCE[0]}" == "$0" ]]; then
    echo "source this file; do not execute it" >&2
    exit 1
fi

# Absolute path for a file that may not exist yet. Relative paths are
# resolved against the current working directory (same rule as the
# desktop-entry writer).
absolute_install_path() {
    local p="$1" dir base
    if [[ "$p" == /* ]]; then
        printf '%s' "$p"
        return 0
    fi
    base="$(basename "$p")"
    dir="$(dirname "$p")"
    mkdir -p "$dir"
    dir="$(cd "$dir" && pwd)"
    printf '%s/%s' "$dir" "$base"
}

# systemd ExecStart token. Safe paths stay bare; anything else is quoted
# so a PREFIX with spaces is one argument, not a split command. `%` is
# doubled, or systemd reads it as a specifier. `$` stays as it is: systemd
# does not expand variables in the program path, and `$$` there names a
# folder with two dollar signs.
systemd_exec_token() {
    local p="$1" escaped
    if [[ "$p" =~ ^[A-Za-z0-9._@/+:-]+$ ]]; then
        printf '%s' "$p"
        return 0
    fi
    escaped="${p//%/%%}"
    escaped="${escaped//\\/\\\\}"
    escaped="${escaped//\"/\\\"}"
    printf '"%s"' "$escaped"
}

# Copy a unit template, replacing every ExecStart= line with `exec_path`.
install_systemd_unit() {
    local src="$1" dest="$2" exec_path="$3"
    local token tmp
    token="$(systemd_exec_token "$exec_path")"
    mkdir -p "$(dirname "$dest")"
    tmp="$(mktemp "$(dirname "$dest")/.unit.XXXXXX")"
    {
        while IFS= read -r line || [[ -n "$line" ]]; do
            case "$line" in
                ExecStart=*) printf 'ExecStart=%s\n' "$token" ;;
                *) printf '%s\n' "$line" ;;
            esac
        done < "$src"
    } > "$tmp"
    chmod 644 "$tmp"
    mv -f "$tmp" "$dest"
}

# Install the daemon unit, the session-env oneshot, and the helper script.
# Paths must already be absolute. Returns non-zero if a template is missing.
install_user_units() {
    local assets_dir="$1"
    local systemd_dir="$2"
    local daemon_bin="$3"
    local helper_src="$4"
    local helper_dest="$5"
    local unit="scuffed-stat-tracker.service"
    local session_unit="scuffed-stat-tracker-session.service"

    if [[ ! -f "$helper_src" ]]; then
        echo "missing session helper: $helper_src" >&2
        return 1
    fi
    if [[ ! -f "$assets_dir/$unit" || ! -f "$assets_dir/$session_unit" ]]; then
        echo "missing systemd unit templates in $assets_dir" >&2
        return 1
    fi

    mkdir -p "$(dirname "$helper_dest")" "$systemd_dir"
    install -m755 "$helper_src" "$helper_dest"
    install_systemd_unit "$assets_dir/$unit" "$systemd_dir/$unit" "$daemon_bin"
    install_systemd_unit \
        "$assets_dir/$session_unit" "$systemd_dir/$session_unit" "$helper_dest"
    # Sets DATA_DIR_DROPIN to the drop-in path when a custom data_dir needs one.
    install_data_dir_dropin "$systemd_dir" "${HOME:-}"
}

# Restart the daemon unit only when it is already running, so a running
# tracker moves to the binary just installed (systemd keeps the old,
# deleted binary until a restart). A stopped or never-enabled unit is left
# alone. Prints "restarted" when it restarted the unit; never fails the
# install.
# $2 is 1 only when that binary loaded (--version). Any other value,
# including a caller that omits it, skips the restart. The source-build
# installer passes 1. The tarball installer passes 1 only after the
# installed copy has loaded.
restart_running_daemon() {
    local systemctl_bin="$1" smoke_ok="${2:-0}"
    local unit="scuffed-stat-tracker.service"
    if [[ "$smoke_ok" != 1 ]]; then
        return 0
    fi
    if "$systemctl_bin" --user is-active --quiet "$unit" 2>/dev/null; then
        if "$systemctl_bin" --user try-restart "$unit" 2>/dev/null; then
            echo restarted
        fi
    fi
    return 0
}

# Start the daemon unit again after an in-app update, when nothing else
# will. The updater stops a running tracker, runs bootstrap.sh, and starts
# the tracker when the install ends; an app that quit mid-install never
# does that last step. The installer cannot tell that stop from a player's
# own Stop, so it starts the unit only when all of these hold:
#   - autostart is on (enabled) and the unit is stopped (inactive; a failed
#     unit is left for the player to see);
#   - the daemon just installed runs ($3 = 1 after the --version check);
#   - the unit stopped no more than 2 minutes before bootstrap.sh began
#     ($2, epoch seconds), and not after now (see unit_stop_epoch);
#   - a graphical session is up (graphical-session.target is active);
#   - the update did not begin with the tracker stopped ($4 = 1, the app's
#     STAT_TRACKER_KEEP_STOPPED: the player stopped it, perhaps just before
#     pressing Update now, which the 2 minute window cannot tell apart).
# Prints one word: "started", "failed", or "skip-<reason>". Prints nothing
# when the unit is not an enabled, stopped one. --no-block: the 0.4.24
# updater waits on this install with no timeout. Never fails the install.
# Epoch seconds when the unit last stopped (InactiveEnterTimestamp), or
# return 1. --timestamp=unix needs systemd 251; Ubuntu 22.04 and Debian 11
# ship older ones, so fall back to --timestamp=utc (247+), then the default
# form, read with date -d. Not the ...Monotonic value: compared with
# /proc/uptime it drifts after a suspend.
unit_stop_epoch() {
    local systemctl_bin="$1" unit="$2" value fmt
    value="$("$systemctl_bin" --user show --timestamp=unix \
        -p InactiveEnterTimestamp --value "$unit" 2>/dev/null)" || value=""
    if [[ "$value" =~ ^@[0-9]+$ ]]; then
        printf '%s\n' "${value#@}"
        return 0
    fi
    for fmt in --timestamp=utc ""; do
        value="$("$systemctl_bin" --user show ${fmt:+"$fmt"} \
            -p InactiveEnterTimestamp --value "$unit" 2>/dev/null)" || value=""
        [[ -n "$value" ]] || continue
        value="$(date -d "$value" +%s 2>/dev/null)" || value=""
        if [[ "$value" =~ ^[0-9]+$ ]]; then
            printf '%s\n' "$value"
            return 0
        fi
    done
    return 1
}

start_enabled_daemon() {
    local systemctl_bin="$1" since="${2:-}" smoke_ok="${3:-0}" keep_stopped="${4:-}"
    local unit="scuffed-stat-tracker.service"
    local enabled active stopped_at now
    enabled="$("$systemctl_bin" --user is-enabled "$unit" 2>/dev/null)" || true
    case "$enabled" in
        enabled|enabled-runtime) ;;
        *) return 0 ;;
    esac
    active="$("$systemctl_bin" --user is-active "$unit" 2>/dev/null)" || true
    [[ "$active" == inactive ]] || return 0
    if [[ "$keep_stopped" == 1 ]]; then
        echo skip-kept-stopped
        return 0
    fi
    if [[ "$smoke_ok" != 1 ]]; then
        echo skip-smoke
        return 0
    fi
    # No leading zero: bash would read 08 as a bad octal number.
    if [[ ! "$since" =~ ^[1-9][0-9]*$ ]]; then
        echo skip-no-bootstrap
        return 0
    fi
    stopped_at="$(unit_stop_epoch "$systemctl_bin" "$unit")" || stopped_at=""
    now="$(date +%s)"
    if [[ ! "$stopped_at" =~ ^[1-9][0-9]*$ ]] \
        || (( stopped_at < since - 120 || stopped_at > now )); then
        echo skip-stopped-earlier
        return 0
    fi
    if ! "$systemctl_bin" --user is-active --quiet graphical-session.target 2>/dev/null; then
        echo skip-no-session
        return 0
    fi
    if "$systemctl_bin" --user start --no-block "$unit" 2>/dev/null; then
        echo started
    else
        echo failed
    fi
    return 0
}

# Absolute data_dir from config.toml. Returns 3 when there is none: no file
# (the tracker then uses the default), no such key, or a relative path the
# unit cannot name. Any other failure means the file could not be read.
data_dir_from_config() {
    local cfg="$1" status=0
    [[ -f "$cfg" ]] || return 3
    python3 - "$cfg" 2>/dev/null <<'PY' || status=$?
import sys
try:
    import tomllib
except ImportError:
    sys.exit(4)
try:
    with open(sys.argv[1], "rb") as fh:
        cfg = tomllib.load(fh)
except Exception:
    sys.exit(2)
raw = cfg.get("data_dir")
if isinstance(raw, str) and raw.startswith("/") and "\n" not in raw and "\0" not in raw:
    while len(raw) > 1 and raw.endswith("/"):
        raw = raw[:-1]
    print(raw)
    sys.exit(0)
sys.exit(3)
PY
    case "$status" in
        0|2|3) return "$status" ;;
    esac
    # No python3, or one older than 3.11 (no tomllib).
    data_dir_from_config_text "$cfg"
}

# The same without python: a plain `data_dir = "..."` line before the first
# [table]. The key in any other form counts as not readable.
data_dir_from_config_text() {
    local cfg="$1" line value found=0 status=0
    local re='^[[:space:]]*data_dir[[:space:]]*=[[:space:]]*("([^"\\]*)"|'"'([^']*)'"')[[:space:]]*(#.*)?$'
    while IFS= read -r line || [[ -n "$line" ]]; do
        [[ "$line" =~ ^[[:space:]]*\[ ]] && break
        if [[ "$line" =~ $re ]]; then
            value="${BASH_REMATCH[2]}${BASH_REMATCH[3]}"
            found=1
            break
        fi
    done 2>/dev/null < "$cfg"
    if [[ "$found" -eq 0 ]]; then
        grep -Eq '^[^#]*data_dir' "$cfg" 2>/dev/null || status=$?
        [[ "$status" -eq 1 ]] && return 3
        return 2
    fi
    [[ "$value" == /* ]] || return 3
    while [[ "$value" == ?*/ ]]; do
        value="${value%/}"
    done
    printf '%s\n' "$value"
}

# True when the unit's ReadWritePaths already covers this absolute path.
data_dir_covered_by_unit() {
    local path="$1" home="$2" runtime="${XDG_RUNTIME_DIR:-}" root
    local data_root config_root prefix
    data_root="$home/.local/share/scuffed-stat-tracker"
    config_root="$home/.config/scuffed-stat-tracker"
    if declare -F install_path_named >/dev/null 2>&1; then
        prefix="${PREFIX:-$home/.local}"
        data_root="$(install_path_named "$home" "$prefix" data scuffed-stat-tracker)" \
            || data_root="$home/.local/share/scuffed-stat-tracker"
        config_root="$(install_path_named "$home" "$prefix" config scuffed-stat-tracker)" \
            || config_root="$home/.config/scuffed-stat-tracker"
    fi
    for root in \
        "$data_root" \
        "$config_root" \
        ${runtime:+"$runtime"}
    do
        [[ -n "$root" ]] || continue
        if [[ "$path" == "$root" || "$path" == "$root"/* ]]; then
            return 0
        fi
    done
    return 1
}

# systemd ReadWritePaths token. Keep in step with sandbox::read_write_paths_token.
systemd_read_write_token() {
    local p="$1"
    p="${p//%/%%}"
    if [[ "$p" == *[[:space:]\\'"']* ]]; then
        p="${p//\\/\\\\}"
        p="${p//\"/\\\"}"
        printf '"-%s"' "$p"
    else
        printf -- '-%s' "$p"
    fi
}

# Write or remove ~/.config/systemd/user/scuffed-stat-tracker.service.d/data-dir.conf
# from the current config. Only a file this installer wrote (marker line) is
# replaced or removed, and it is kept when the config could not be read: without
# it a tracker with a custom data_dir cannot write and does not start.
# DATA_DIR_DROPIN is the path when a drop-in is left in place, and
# DATA_DIR_DROPIN_WRITTEN is 1 when this run wrote it.
install_data_dir_dropin() {
    local systemd_dir="$1" home="$2"
    local dropdir="$systemd_dir/scuffed-stat-tracker.service.d"
    local drop="$dropdir/data-dir.conf"
    local cfg data_dir read_status line lines="" unread=0
    local -a cfgs=()
    DATA_DIR_DROPIN=""
    DATA_DIR_DROPIN_WRITTEN=0
    if [[ -z "$home" ]]; then
        return 0
    fi
    if [[ -f "$drop" ]] && ! grep -q 'scuffed-stat-tracker data_dir drop-in' "$drop"; then
        echo "leaving $drop alone (not written by this installer)" >&2 || true
        return 0
    fi
    if [[ -n "${SCUFFED_CONFIG_FILE:-}" ]]; then
        cfgs=("$SCUFFED_CONFIG_FILE")
    else
        # The tracker reads its config from XDG_CONFIG_HOME when that is set.
        # The service may not have a variable this shell has, so a folder
        # named in either file counts.
        if [[ "${XDG_CONFIG_HOME:-}" == /* ]]; then
            cfgs+=("$XDG_CONFIG_HOME/scuffed-stat-tracker/config.toml")
        fi
        cfgs+=("$home/.config/scuffed-stat-tracker/config.toml")
    fi
    for cfg in "${cfgs[@]}"; do
        read_status=0
        data_dir="$(data_dir_from_config "$cfg")" || read_status=$?
        if [[ "$read_status" -eq 0 ]]; then
            data_dir_covered_by_unit "$data_dir" "$home" && continue
            line="ReadWritePaths=$(systemd_read_write_token "$data_dir")"$'\n'
            [[ "$lines" == *"$line"* ]] || lines+="$line"
        elif [[ "$read_status" -ne 3 ]]; then
            unread=1
            echo "could not read data_dir from $cfg, so it was not checked that the tracker can write to its data folder" >&2 || true
        fi
    done
    if [[ "$unread" -eq 1 && -f "$drop" ]]; then
        echo "kept $drop as it was" >&2 || true
        DATA_DIR_DROPIN="$drop"
        return 0
    fi
    if [[ -z "$lines" ]]; then
        rm -f "$drop"
        rmdir "$dropdir" 2>/dev/null || true
        return 0
    fi
    mkdir -p "$dropdir"
    cat > "$drop" <<EOF
# scuffed-stat-tracker data_dir drop-in
# ProtectSystem=strict only writes the default data dir, the config dir,
# and the session runtime dir. This path is outside those.
[Service]
${lines%$'\n'}
EOF
    chmod 644 "$drop"
    DATA_DIR_DROPIN="$drop"
    DATA_DIR_DROPIN_WRITTEN=1
}
