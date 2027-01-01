#!/usr/bin/env bash
# Canonical paths a bootstrap.sh install writes, and the only paths an
# uninstall may remove. install.sh, uninstall.sh, bootstrap.sh --uninstall,
# and the desktop app all read this file. Do not keep a second copy.
#
# Source this file. Do not execute it.
#
# Each spec line is: category  when  template
#   when = always | purge
#   purge paths are local data. They are removed only with --purge,
#   or when the desktop checkbox is on.
# Placeholders: {prefix}  {home}

if [[ "${BASH_SOURCE[0]}" == "$0" ]]; then
    echo "source this file; do not execute it" >&2
    exit 1
fi

install_path_specs() {
    cat <<'EOF'
bin always {prefix}/bin/scuffed-stat-tracker
bin always {prefix}/bin/stat-tracker-gui
bin always {prefix}/bin/scuffed-stat-tracker-uninstall
libdir always {prefix}/lib/scuffed-stat-tracker
desktop always {home}/.local/share/applications/scuffed-stat-tracker.desktop
unit always {home}/.config/systemd/user/scuffed-stat-tracker.service
unit always {home}/.config/systemd/user/scuffed-stat-tracker-session.service
dropin always {home}/.config/systemd/user/scuffed-stat-tracker.service.d/data-dir.conf
autostart always {home}/.config/systemd/user/graphical-session.target.wants/scuffed-stat-tracker.service
helper always {prefix}/lib/scuffed-stat-tracker/import-session-env.sh
list always {prefix}/lib/scuffed-stat-tracker/install-paths.sh
manifest always {prefix}/share/scuffed-stat-tracker/install-manifest.txt
licenses always {prefix}/share/licenses/scuffed-stat-tracker
data purge {home}/.local/share/scuffed-stat-tracker
config purge {home}/.config/scuffed-stat-tracker
EOF
}

# Exit 0 when classic OCR is asked off for this install: `ocr = "off"` on
# the root table of config.toml (before the first [table]), or
# STAT_TRACKER_OCR=off in the environment. The value reads the way the
# tracker reads it: any case, spaces around it ignored. A missing or
# unreadable config, any other value, and STAT_TRACKER_OCR=on mean OCR is on.
#
# The installers still check for Tesseract and its model: the tracker keeps
# classic OCR on when it has to (a reader pack is missing), so "asked off"
# is not "not needed". They only word a missing model as a note.
#   $1 = home directory
config_ocr_is_off() {
    local home="$1" env_value="${STAT_TRACKER_OCR:-}"
    env_value="${env_value,,}"
    # Spaces around the word are ignored, as the tracker does. Spaces inside
    # it make it another word.
    env_value="${env_value#"${env_value%%[![:space:]]*}"}"
    env_value="${env_value%"${env_value##*[![:space:]]}"}"
    case "$env_value" in
        off) return 0 ;;
        on) return 1 ;;
    esac
    local cfg="${XDG_CONFIG_HOME:-$home/.config}/scuffed-stat-tracker/config.toml"
    [[ -f "$cfg" && -r "$cfg" ]] || return 1
    local line
    local word='[[:space:]]*[oO][fF][fF][[:space:]]*'
    local off_re='^[[:space:]]*ocr[[:space:]]*=[[:space:]]*("'"$word"'"|'"'$word'"')[[:space:]]*(#.*)?$'
    while IFS= read -r line || [[ -n "$line" ]]; do
        if [[ "$line" =~ ^[[:space:]]*\[ ]]; then
            return 1
        fi
        if [[ "$line" =~ $off_re ]]; then
            return 0
        fi
    done < "$cfg"
    return 1
}

expand_install_template() {
    local template="$1" home="$2" prefix="$3"
    template="${template//\{home\}/$home}"
    template="${template//\{prefix\}/$prefix}"
    printf '%s\n' "$template"
}

# stdout: category when absolute-path
# Optional third arg filters on `when` (always or purge).
expanded_install_paths() {
    local home="$1" prefix="$2" when_filter="${3:-}"
    local cat when template path
    while read -r cat when template; do
        [[ -z "${cat:-}" || "$cat" == \#* ]] && continue
        if [[ -n "$when_filter" && "$when" != "$when_filter" ]]; then
            continue
        fi
        path="$(expand_install_template "$template" "$home" "$prefix")"
        printf '%s %s %s\n' "$cat" "$when" "$path"
    done < <(install_path_specs)
}

# Absolute path for one spec. category + basename must match one line.
# The loop reads the whole list, not up to the match: the installers ignore
# SIGPIPE, so a reader that stopped early would leave the writer printing
# "write error: Broken pipe".
install_path_named() {
    local home="$1" prefix="$2" want_cat="$3" base="$4"
    local cat when path found=""
    while read -r cat when path; do
        if [[ -z "$found" && "$cat" == "$want_cat" && "$(basename "$path")" == "$base" ]]; then
            found="$path"
        fi
    done < <(expanded_install_paths "$home" "$prefix")
    [[ -n "$found" ]] || return 1
    printf '%s\n' "$found"
}

# The folders that can hold config.toml and session.env, one per line. The
# tracker and the app follow XDG_CONFIG_HOME when it is an absolute path.
# session.env, and config.toml of a tracker service without that variable,
# are in the listed ~/.config folder.
settings_dirs() {
    local home="$1" prefix="$2" listed own=""
    listed="$(install_path_named "$home" "$prefix" config scuffed-stat-tracker)" || return 1
    if [[ "${XDG_CONFIG_HOME:-}" == /* ]]; then
        own="${XDG_CONFIG_HOME%/}/scuffed-stat-tracker"
    fi
    if [[ -n "$own" && "$own" != "$listed" ]]; then
        printf '%s\n' "$own"
    fi
    printf '%s\n' "$listed"
}

# The program of the first line `KEY=program` in a unit or desktop file.
# Quotes, %h and %% are read the way the installer writes them.
#   $1 = file  $2 = key  $3 = home directory
program_in_file() {
    local file="$1" key="$2" home="$3" line="" value=""
    [[ -f "$file" && -r "$file" ]] || return 1
    while IFS= read -r line || [[ -n "$line" ]]; do
        if [[ "$line" == "$key="* ]]; then
            value="${line#"$key="}"
            break
        fi
    done < "$file"
    if [[ "$value" == \"*\" ]]; then
        value="${value:1:${#value}-2}"
        value="${value//\\\"/\"}"
        value="${value//\\\\/\\}"
    else
        value="${value%% *}"
    fi
    value="${value//%h/"$home"}"
    value="${value//%%/%}"
    [[ "$value" == /* ]] || return 1
    printf '%s\n' "$value"
}

# True when program $1 is installed and is not $2.
is_another_program() {
    local program="$1" ours="$2"
    [[ -e "$program" && "$program" != "$ours" ]] || return 1
    [[ ! ( "$(basename -- "$program")" == "$(basename -- "$ours")" \
        && "$(dirname -- "$program")" -ef "$(dirname -- "$ours")" ) ]]
}

# User unit folders, the one systemd takes first on top. A test sets
# SCUFFED_SYSTEM_UNIT_DIRS so it does not see this machine's own package.
user_unit_dirs() {
    local home="$1"
    printf '%s\n' "$home/.config/systemd/user"
    printf '%s\n' "${SCUFFED_SYSTEM_UNIT_DIRS:-/etc/systemd/user:/usr/local/lib/systemd/user:/usr/lib/systemd/user}" \
        | tr ':' '\n'
}

# The tracker program the user service starts now. Fails with no unit.
service_program() {
    local home="$1" dir file found=""
    while IFS= read -r dir; do
        file="$dir/scuffed-stat-tracker.service"
        if [[ -z "$found" && -f "$file" ]]; then
            found="$file"
        fi
    done < <(user_unit_dirs "$home")
    [[ -n "$found" ]] || return 1
    program_in_file "$found" ExecStart "$home"
}

# The tracker program of another install that a user unit names, whether or
# not that unit is the one in use. Fails when there is none.
#   $1 = home directory  $2 = this install's tracker program
other_install_program() {
    local home="$1" ours="$2" dir program found=""
    while IFS= read -r dir; do
        program="$(program_in_file "$dir/scuffed-stat-tracker.service" ExecStart "$home")" || continue
        if [[ -z "$found" ]] && is_another_program "$program" "$ours"; then
            found="$program"
        fi
    done < <(user_unit_dirs "$home")
    [[ -n "$found" ]] || return 1
    printf '%s\n' "$found"
}

# Stop and disable these user units before any installed file is removed.
# The timer may not exist. disable --now is still attempted.
systemd_units_to_disable() {
    cat <<'EOF'
scuffed-stat-tracker.service
scuffed-stat-tracker.timer
scuffed-stat-tracker-session.service
EOF
}

valid_package_name() {
    [[ "$1" =~ ^[A-Za-z0-9][A-Za-z0-9.+_-]*$ ]]
}

# Print "pacman NAME" or "apt NAME" when a package owns $1.
package_owner_of() {
    local target="$1" line pkg
    [[ -n "$target" && -e "$target" ]] || return 1
    if command -v pacman >/dev/null 2>&1; then
        if line="$(pacman -Qo "$target" 2>/dev/null)"; then
            pkg="$(printf '%s\n' "$line" | sed -n 's/.* is owned by \([^ ][^ ]*\).*/\1/p')"
            if valid_package_name "$pkg"; then
                printf 'pacman %s\n' "$pkg"
                return 0
            fi
        fi
    fi
    if command -v dpkg >/dev/null 2>&1; then
        if line="$(dpkg -S "$target" 2>/dev/null)"; then
            pkg="${line%%:*}"
            pkg="${pkg#"${pkg%%[![:space:]]*}"}"
            if valid_package_name "$pkg"; then
                printf 'apt %s\n' "$pkg"
                return 0
            fi
        fi
    fi
    return 1
}

package_remove_command() {
    local kind="$1" pkg="$2"
    case "$kind" in
        pacman) printf 'sudo pacman -R %s\n' "$pkg" ;;
        apt) printf 'sudo apt remove %s\n' "$pkg" ;;
        *) return 1 ;;
    esac
}
