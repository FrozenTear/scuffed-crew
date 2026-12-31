#!/usr/bin/env bash
# Discriminating tests for the systemd session-env install.
#
# The pre-fix installer copied assets/scuffed-stat-tracker.service unchanged,
# so ExecStart stayed %h/.local/bin/scuffed-stat-tracker for every PREFIX and
# the user manager never received WAYLAND_DISPLAY / DISPLAY. These checks
# fail on that installer.
set -euo pipefail
# Never reach the real user manager. install.sh, uninstall.sh and
# import-session-env.sh call `systemctl --user` through SCUFFED_SYSTEMCTL;
# unset, a local run would stop and disable the developer's own tracker.
# Checks that need a recording stand-in pass their own on the command.
export SCUFFED_SYSTEMCTL=/bin/true

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
DIST="$ROOT/dist"
INSTALL="$DIST/install.sh"
UNINSTALL="$DIST/uninstall.sh"
HELPER="$DIST/import-session-env.sh"
UNIT_LIB="$DIST/systemd-unit.sh"
TEMPLATE="$ROOT/assets/scuffed-stat-tracker.desktop"
UNIT="$ROOT/assets/scuffed-stat-tracker.service"
SESSION_UNIT="$ROOT/assets/scuffed-stat-tracker-session.service"

fail() { echo "FAIL: $*" >&2; exit 1; }
pass() { echo "PASS: $*" >&2; }

[[ -f "$INSTALL" && -f "$HELPER" && -f "$UNIT_LIB" ]] || fail "missing installer files"
[[ -f "$UNIT" && -f "$SESSION_UNIT" && -f "$TEMPLATE" ]] || fail "missing unit templates"

# Sandbox directives live in the templates. install.sh copies them through
# (it only rewrites ExecStart), so the installed units must match.
assert_daemon_sandbox() {
    local unit="$1"
    grep -q '^NoNewPrivileges=yes$' "$unit" \
        || fail "$unit missing NoNewPrivileges=yes"
    grep -q '^ProtectSystem=strict$' "$unit" \
        || fail "$unit missing ProtectSystem=strict"
    grep -q '^ReadWritePaths=' "$unit" \
        || fail "$unit missing ReadWritePaths="
    grep -q '%t' "$unit" \
        || fail "$unit ReadWritePaths does not include the runtime dir (%t)"
    if grep -q '^PrivateDevices=' "$unit"; then
        fail "$unit sets PrivateDevices= (evdev /dev/input must stay reachable)"
    fi
    if grep -q '^DeviceAllow=' "$unit"; then
        fail "$unit sets DeviceAllow= (device policy must stay permissive)"
    fi
}

assert_daemon_sandbox "$UNIT"
grep -q '%h/.local/share/scuffed-stat-tracker' "$UNIT" \
    || fail "daemon unit ReadWritePaths missing the data dir"
grep -q '%h/.config/scuffed-stat-tracker' "$UNIT" \
    || fail "daemon unit ReadWritePaths missing the config/state dir"
if grep -q '^PrivateTmp=' "$UNIT"; then
    fail "daemon unit sets PrivateTmp= (that hides /tmp/.X11-unix)"
fi
pass "daemon unit template carries the sandbox"

# The session oneshot reads the compositor's /proc/<pid>/environ. A user
# manager applies nearly every sandbox option through a new user namespace,
# where the kernel refuses that read. So this is a list of what the unit may
# set, not of what it may not: a new option belongs here only after checking
# that `systemd-run --user -p <option> readlink /proc/self/ns/user` prints
# the same namespace as without it.
assert_session_unit_has_no_namespace() {
    local unit="$1" extra
    extra="$(awk '/^\[/ { s = $0; next } s == "[Service]" && /^[^#;[:space:]]/' "$unit" \
        | grep -vE '^(Type=oneshot|ExecStart=.+|NoNewPrivileges=yes)$' || true)"
    [[ -z "$extra" ]] \
        || fail "$unit sets options that may put it in a user namespace: $extra"
    grep -qx 'NoNewPrivileges=yes' "$unit" || fail "$unit missing NoNewPrivileges=yes"
}
assert_session_unit_has_no_namespace "$SESSION_UNIT"
pass "session unit sets nothing that makes a user namespace"

# Memory cap (2026-10-15 OOM on Soot): soft limit under the hard one, both
# above the ~1 GB daemon peak.
grep -qx 'MemoryHigh=1200M' "$UNIT" || fail "daemon unit missing MemoryHigh=1200M"
grep -qx 'MemoryMax=1500M' "$UNIT" || fail "daemon unit missing MemoryMax=1500M"
grep -qx 'MemorySwapMax=256M' "$UNIT" || fail "daemon unit missing MemorySwapMax=256M"
pass "daemon unit caps its memory"

# OCR runs with one OpenMP thread (alpha.7 C1). libgomp reads the variable
# when the binary loads, so for a systemd start the unit is the only place
# that can set it. It must be one live [Service] directive, with no second
# assignment that would win over it.
assert_omp_limit() {
    local unit="$1" section
    [[ "$(grep -c '^Environment=OMP_THREAD_LIMIT=1$' "$unit")" == 1 ]] \
        || fail "$unit does not set Environment=OMP_THREAD_LIMIT=1 exactly once"
    section="$(awk '/^\[/ { s = $0 } /^Environment=OMP_THREAD_LIMIT=1$/ { print s }' "$unit")"
    [[ "$section" == "[Service]" ]] \
        || fail "$unit sets OMP_THREAD_LIMIT outside [Service] (in ${section:-no section})"
    [[ "$(grep -v '^[[:space:]]*#' "$unit" | grep -c 'OMP_THREAD_LIMIT')" == 1 ]] \
        || fail "$unit assigns OMP_THREAD_LIMIT more than once"
}
assert_omp_limit "$UNIT"
pass "daemon unit template sets OMP_THREAD_LIMIT=1"

# ── pure ExecStart quoting ────────────────────────────────────────────────────

# shellcheck source=systemd-unit.sh
source "$UNIT_LIB"
bare="$(systemd_exec_token "/home/user/.local/bin/scuffed-stat-tracker")"
[[ "$bare" == "/home/user/.local/bin/scuffed-stat-tracker" ]] \
    || fail "safe path was quoted: $bare"
quoted="$(systemd_exec_token "/home/user/my prefix/bin/scuffed-stat-tracker")"
[[ "$quoted" == '"/home/user/my prefix/bin/scuffed-stat-tracker"' ]] \
    || fail "spaced path not quoted: $quoted"
# `%` is a specifier in ExecStart. `$` is not expanded in the program path,
# and doubling it would name another file.
odd="$(systemd_exec_token '/opt/50%h $HOME/bin/scuffed-stat-tracker')"
[[ "$odd" == '"/opt/50%%h $HOME/bin/scuffed-stat-tracker"' ]] \
    || fail "percent or dollar in the ExecStart path: $odd"
pct="$(systemd_read_write_token "/var/lib/scuffed%stats")"
[[ "$pct" == "-/var/lib/scuffed%%stats" ]] \
    || fail "percent was not escaped: $pct"
space_tok="$(systemd_read_write_token "/var/lib/scuffed stats")"
[[ "$space_tok" == '"-/var/lib/scuffed stats"' ]] \
    || fail "spaced data_dir token not quoted: $space_tok"
pass "systemd ExecStart quoting"

# ── helper: compositor environ beats a stale process environment ─────────────

TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT

write_environ() {
    local dest="$1"
    shift
    : > "$dest"
    local kv
    for kv in "$@"; do
        printf '%s\0' "$kv" >> "$dest"
    done
}

PROC="$TMP/proc"
# pid 99 is a same-user shell that happens to have WAYLAND_DISPLAY. It must
# not be treated as the session - only known compositor comm names count.
mkdir -p "$PROC/20" "$PROC/10" "$PROC/99"
printf 'sway\n' > "$PROC/20/comm"
printf 'Xwayland\n' > "$PROC/10/comm"
printf 'bash\n' > "$PROC/99/comm"
write_environ "$PROC/20/environ" \
    "WAYLAND_DISPLAY=wayland-1" \
    "XDG_CURRENT_DESKTOP=sway" \
    "XDG_SESSION_TYPE=wayland" \
    "WAYLAND_DISPLAY_EVIL=wayland-1;rm"
write_environ "$PROC/10/environ" \
    "DISPLAY=:0" \
    "XDG_SESSION_TYPE=x11" \
    "XDG_CURRENT_DESKTOP=not a desktop"
write_environ "$PROC/99/environ" "WAYLAND_DISPLAY=wayland-7"

FAKE_CTL="$TMP/systemctl"
LOG="$TMP/systemctl.log"
cat > "$FAKE_CTL" << EOF
#!/bin/sh
printf '%s\n' "\$*" >> "$LOG"
printf 'ENV WAYLAND_DISPLAY=%s\n' "\${WAYLAND_DISPLAY-}" >> "$LOG"
printf 'ENV DISPLAY=%s\n' "\${DISPLAY-}" >> "$LOG"
printf 'ENV XDG_CURRENT_DESKTOP=%s\n' "\${XDG_CURRENT_DESKTOP-}" >> "$LOG"
printf 'ENV XDG_SESSION_TYPE=%s\n' "\${XDG_SESSION_TYPE-}" >> "$LOG"
exit 0
EOF
chmod +x "$FAKE_CTL"

ENV_FILE="$TMP/session.env"
# Stale manager/process values must lose to the compositor.
env -u WAYLAND_DISPLAY -u DISPLAY -u XDG_CURRENT_DESKTOP -u XDG_SESSION_TYPE \
    WAYLAND_DISPLAY=wayland-9 \
    DISPLAY=:99 \
    XDG_SESSION_TYPE=tty \
    HOME="$TMP/home" \
    SCUFFED_PROC_ROOT="$PROC" \
    SCUFFED_SYSTEMCTL="$FAKE_CTL" \
    SCUFFED_SESSION_ENV_FILE="$ENV_FILE" \
    bash "$HELPER"

[[ -f "$ENV_FILE" ]] || fail "session.env was not written"
grep -qx 'WAYLAND_DISPLAY=wayland-1' "$ENV_FILE" \
    || fail "compositor WAYLAND_DISPLAY lost. file: $(cat "$ENV_FILE")"
grep -qx 'DISPLAY=:0' "$ENV_FILE" \
    || fail "Xwayland DISPLAY was not kept. file: $(cat "$ENV_FILE")"
grep -qx 'XDG_CURRENT_DESKTOP=sway' "$ENV_FILE" \
    || fail "desktop name not taken from sway. file: $(cat "$ENV_FILE")"
grep -qx 'XDG_SESSION_TYPE=wayland' "$ENV_FILE" \
    || fail "session type did not prefer sway over Xwayland. file: $(cat "$ENV_FILE")"
grep -q 'wayland-9\|wayland-7\|:99\|XDG_SESSION_TYPE=tty\|not a desktop\|;rm' "$ENV_FILE" \
    && fail "stale or invalid value landed in session.env: $(cat "$ENV_FILE")"
grep -q 'import-environment' "$LOG" || fail "systemctl import-environment was not called: $(cat "$LOG")"

# The installers ignore SIGPIPE, and the helper inherits that. Its log
# lines must not stop it when stderr is closed (the app that ran the
# update quit): session.env is still written and the exit is 0.
rm -f "$ENV_FILE" "$TMP/helper-closed.code"
set +e
# shellcheck disable=SC2016 # $1 and $2 are expanded by the inner bash
env -u WAYLAND_DISPLAY -u DISPLAY -u XDG_CURRENT_DESKTOP -u XDG_SESSION_TYPE \
    HOME="$TMP/home" \
    SCUFFED_PROC_ROOT="$PROC" \
    SCUFFED_SYSTEMCTL="$FAKE_CTL" \
    SCUFFED_SESSION_ENV_FILE="$ENV_FILE" \
    bash -c 'trap "" PIPE; sleep 0.3; bash "$1"; echo "$?" > "$2"' \
    _ "$HELPER" "$TMP/helper-closed.code" 2>&1 | true
set -e
[[ "$(cat "$TMP/helper-closed.code" 2>/dev/null)" == 0 ]] \
    || fail "session helper failed on a closed stderr (exit $(cat "$TMP/helper-closed.code" 2>/dev/null))"
grep -qx 'WAYLAND_DISPLAY=wayland-1' "$ENV_FILE" \
    || fail "session helper on a closed stderr did not write session.env"
pass "session helper survives a closed stderr"
grep -qx 'ENV WAYLAND_DISPLAY=wayland-1' "$LOG" \
    || fail "import did not export compositor WAYLAND_DISPLAY: $(cat "$LOG")"
grep -qx 'ENV DISPLAY=:0' "$LOG" || fail "import did not export DISPLAY: $(cat "$LOG")"
# Mode: not world-readable (the file can name a display socket).
mode="$(stat -c %a "$ENV_FILE")"
[[ "$mode" == "600" ]] || fail "session.env mode is $mode, want 600"
pass "compositor environ overrides stale process env"

# ── helper: KDE_SESSION_VERSION is carried from kwin_wayland, validated ─────
KPROC="$TMP/kproc"
mkdir -p "$KPROC/40" "$KPROC/41"
printf 'kwin_wayland\n' > "$KPROC/40/comm"
printf 'plasmashell\n' > "$KPROC/41/comm"
write_environ "$KPROC/40/environ" \
    "WAYLAND_DISPLAY=wayland-0" \
    "XDG_CURRENT_DESKTOP=KDE" \
    "KDE_SESSION_VERSION=6"
write_environ "$KPROC/41/environ" "KDE_SESSION_VERSION=6;rm"
KENV="$TMP/kde-session.env"
env -u WAYLAND_DISPLAY -u DISPLAY -u XDG_CURRENT_DESKTOP -u XDG_SESSION_TYPE -u KDE_SESSION_VERSION \
    HOME="$TMP/home" \
    SCUFFED_PROC_ROOT="$KPROC" \
    SCUFFED_SYSTEMCTL="$FAKE_CTL" \
    SCUFFED_SESSION_ENV_FILE="$KENV" \
    bash "$HELPER" 2> "$TMP/kde.err"
grep -qx 'KDE_SESSION_VERSION=6' "$KENV" \
    || fail "KDE_SESSION_VERSION not carried from kwin_wayland: $(cat "$KENV")"
grep -q ';rm' "$KENV" && fail "invalid KDE_SESSION_VERSION landed: $(cat "$KENV")"
pass "KDE_SESSION_VERSION carried and validated"

# Invalid process value is dropped when no compositor has the key.
mkdir -p "$TMP/empty-proc"
rm -f "$LOG" "$ENV_FILE"
env -u DISPLAY -u XDG_CURRENT_DESKTOP -u XDG_SESSION_TYPE \
    WAYLAND_DISPLAY='wayland-1;touch /tmp/pwned' \
    HOME="$TMP/home" \
    SCUFFED_PROC_ROOT="$TMP/empty-proc" \
    SCUFFED_SYSTEMCTL="$FAKE_CTL" \
    SCUFFED_SESSION_ENV_FILE="$ENV_FILE" \
    bash "$HELPER"
grep -q 'WAYLAND_DISPLAY=' "$ENV_FILE" \
    && fail "invalid WAYLAND_DISPLAY was written: $(cat "$ENV_FILE")"
if [[ -f "$LOG" ]] && grep -q 'import-environment' "$LOG"; then
    fail "import-environment ran with no valid variables: $(cat "$LOG")"
fi
pass "invalid session values are not imported"

# systemctl failure still leaves session.env and exits 0.
rm -f "$ENV_FILE"
cat > "$FAKE_CTL" << 'EOF'
#!/bin/sh
exit 1
EOF
chmod +x "$FAKE_CTL"
env -u WAYLAND_DISPLAY -u DISPLAY -u XDG_CURRENT_DESKTOP -u XDG_SESSION_TYPE \
    HOME="$TMP/home" \
    SCUFFED_PROC_ROOT="$PROC" \
    SCUFFED_SYSTEMCTL="$FAKE_CTL" \
    SCUFFED_SESSION_ENV_FILE="$ENV_FILE" \
    bash "$HELPER"
grep -qx 'WAYLAND_DISPLAY=wayland-1' "$ENV_FILE" \
    || fail "session.env missing after systemctl failure"
pass "systemctl failure still writes session.env"

# A busy desktop: thousands of processes, one compositor. The scan reads
# each comm once with no command per process, so it stays fast, finds
# niri, and says nothing about processes it cannot read or that are gone.
BUSY="$TMP/busy-proc"
mkdir -p "$BUSY"
for ((n = 1000; n < 4000; n++)); do
    mkdir "$BUSY/$n"
    printf 'kworker\n' > "$BUSY/$n/comm"
done
mkdir -p "$BUSY/4242" "$BUSY/4243" "$BUSY/4244"
printf 'niri\n' > "$BUSY/4242/comm"
write_environ "$BUSY/4242/environ" "WAYLAND_DISPLAY=wayland-1" "XDG_CURRENT_DESKTOP=niri"
# 4243 exited mid-scan (no comm); 4244 cannot be read.
printf 'niri\n' > "$BUSY/4244/comm"
chmod 000 "$BUSY/4244/comm"
rm -f "$ENV_FILE"
ERR="$TMP/busy.err"
start_ns="$(date +%s%N)"
env -u WAYLAND_DISPLAY -u DISPLAY -u XDG_CURRENT_DESKTOP -u XDG_SESSION_TYPE \
    HOME="$TMP/home" \
    SCUFFED_PROC_ROOT="$BUSY" \
    SCUFFED_SYSTEMCTL="$FAKE_CTL" \
    SCUFFED_SESSION_ENV_FILE="$ENV_FILE" \
    bash "$HELPER" 2> "$ERR"
took_ms=$(( ($(date +%s%N) - start_ns) / 1000000 ))
chmod 600 "$BUSY/4244/comm"
grep -qx 'WAYLAND_DISPLAY=wayland-1' "$ENV_FILE" \
    || fail "niri not found in a busy process table. file: $(cat "$ENV_FILE")"
grep -qi 'no such file\|permission denied' "$ERR" \
    && fail "the scan was not quiet about unreadable processes: $(cat "$ERR")"
[[ "$took_ms" -lt 5000 ]] || fail "scan of 3000 processes took ${took_ms} ms"
grep -q 'session source: compositor pid 4242 (niri); scanned [0-9]* processes in [0-9]* ms' "$ERR" \
    || fail "no session source line for QA: $(cat "$ERR")"
pass "busy process table scanned in ${took_ms} ms, quietly"

# Mint Cinnamon on X11: Xorg has DISPLAY only, cinnamon has the desktop.
MINT="$TMP/mint-proc"
mkdir -p "$MINT/300" "$MINT/301"
printf 'Xorg\n' > "$MINT/300/comm"
printf 'cinnamon\n' > "$MINT/301/comm"
write_environ "$MINT/300/environ" "DISPLAY=:1"
write_environ "$MINT/301/environ" "DISPLAY=:0" "XDG_CURRENT_DESKTOP=X-Cinnamon" "XDG_SESSION_TYPE=x11"
rm -f "$ENV_FILE"
env -u WAYLAND_DISPLAY -u DISPLAY -u XDG_CURRENT_DESKTOP -u XDG_SESSION_TYPE \
    HOME="$TMP/home" \
    SCUFFED_PROC_ROOT="$MINT" \
    SCUFFED_SYSTEMCTL="$FAKE_CTL" \
    SCUFFED_SESSION_ENV_FILE="$ENV_FILE" \
    bash "$HELPER" 2> "$ERR"
grep -qx 'DISPLAY=:0' "$ENV_FILE" || fail "cinnamon DISPLAY did not win over Xorg: $(cat "$ENV_FILE")"
grep -qx 'XDG_CURRENT_DESKTOP=X-Cinnamon' "$ENV_FILE" || fail "Cinnamon desktop lost: $(cat "$ENV_FILE")"
grep -q 'session source: compositor pid 301 (cinnamon)' "$ERR" || fail "Mint source line: $(cat "$ERR")"
pass "Mint Cinnamon X11 session is read from cinnamon"

# The overall limit: a scan past it stops and keeps what it found.
rm -f "$ENV_FILE"
env -u WAYLAND_DISPLAY -u DISPLAY -u XDG_CURRENT_DESKTOP -u XDG_SESSION_TYPE \
    WAYLAND_DISPLAY=wayland-3 \
    HOME="$TMP/home" \
    SCUFFED_PROC_ROOT="$BUSY" \
    SCUFFED_SCAN_LIMIT_SECS=0 \
    SCUFFED_SYSTEMCTL="$FAKE_CTL" \
    SCUFFED_SESSION_ENV_FILE="$ENV_FILE" \
    bash "$HELPER" 2> "$ERR"
grep -q 'compositor scan stopped' "$ERR" || fail "scan limit was not logged: $(cat "$ERR")"
grep -qx 'WAYLAND_DISPLAY=wayland-3' "$ENV_FILE" \
    || fail "process environment fallback lost after the scan limit: $(cat "$ENV_FILE")"
pass "scan limit falls back to the process environment"

# ── helper: the socket a compositor serves ───────────────────────────────────

# A helper run with no session variables of its own. $1 is the process
# table, $2 the session.env; more VAR=value arguments are its environment.
run_helper() {
    local proc="$1" file="$2"
    shift 2
    rm -f "$LOG"
    env -u WAYLAND_DISPLAY -u DISPLAY -u XDG_CURRENT_DESKTOP -u XDG_SESSION_TYPE \
        -u KDE_SESSION_VERSION \
        HOME="$TMP/home" \
        XDG_RUNTIME_DIR="$TMP/run" \
        SCUFFED_PROC_ROOT="$proc" \
        SCUFFED_SYSTEMCTL="$FAKE_CTL" \
        SCUFFED_SESSION_ENV_FILE="$file" \
        "$@" bash "$HELPER" 2> "$ERR" \
        || fail "helper exited $?: $(cat "$ERR")"
}
cat > "$FAKE_CTL" << EOF
#!/bin/sh
printf '%s\n' "\$*" >> "$LOG"
EOF
chmod +x "$FAKE_CTL"

# labwc started from a text console: the environment it was started with has
# no WAYLAND_DISPLAY. /proc/locks says which socket's lock it holds.
# wayland-1 is another compositor's, and wayland-3 is left over from a crash.
SOCK="$TMP/sock-proc"
mkdir -p "$SOCK/50" "$TMP/run"
printf 'labwc\n' > "$SOCK/50/comm"
write_environ "$SOCK/50/environ" "XDG_SESSION_TYPE=wayland"
touch "$TMP/run/wayland-1.lock" "$TMP/run/wayland-2.lock" "$TMP/run/wayland-2-restricted.lock" \
    "$TMP/run/wayland-3.lock"
flock_line() { # process, lock name
    printf '7: FLOCK  ADVISORY  WRITE %s 00:4a:%s 0 EOF\n' \
        "$1" "$(stat -c %i "$TMP/run/$2.lock")"
}
{
    echo '1: POSIX  ADVISORY  READ 50 00:23:1 128 128'
    flock_line 9 wayland-1
    flock_line 50 wayland-2-restricted
    flock_line 50 wayland-2
} > "$SOCK/locks"
rm -f "$ENV_FILE"
run_helper "$SOCK" "$ENV_FILE" WAYLAND_DISPLAY=wayland-1
grep -qx 'WAYLAND_DISPLAY=wayland-2' "$ENV_FILE" \
    || fail "the socket labwc serves was not found: $(cat "$ENV_FILE" "$ERR")"
grep -q 'import-environment WAYLAND_DISPLAY' "$LOG" || fail "the socket was not imported: $(cat "$LOG")"
# One that was started with a DISPLAY is a window inside an X11 session.
write_environ "$SOCK/50/environ" "DISPLAY=:0" "XDG_SESSION_TYPE=x11"
run_helper "$SOCK" "$ENV_FILE"
grep -q 'WAYLAND_DISPLAY' "$ENV_FILE" && fail "a nested compositor's socket was used: $(cat "$ENV_FILE")"
pass "WAYLAND_DISPLAY is the socket the compositor serves"

# A headless compositor for a remote desktop serves a socket too. The
# desktop on the screen is the one its shell was started with.
HEADLESS="$TMP/headless-proc"
mkdir -p "$HEADLESS/51" "$HEADLESS/52"
printf 'sway\n' > "$HEADLESS/51/comm"
write_environ "$HEADLESS/51/environ" "WLR_BACKENDS=headless"
printf 'plasmashell\n' > "$HEADLESS/52/comm"
flock_line 51 wayland-1 > "$HEADLESS/locks"
write_environ "$HEADLESS/52/environ" "WAYLAND_DISPLAY=wayland-0" "XDG_CURRENT_DESKTOP=KDE"
run_helper "$HEADLESS" "$ENV_FILE"
grep -qx 'WAYLAND_DISPLAY=wayland-0' "$ENV_FILE" \
    || fail "a headless compositor replaced the desktop's display: $(cat "$ENV_FILE")"
write_environ "$HEADLESS/52/environ" "DISPLAY=:0" "XDG_CURRENT_DESKTOP=KDE"
run_helper "$HEADLESS" "$ENV_FILE"
grep -q 'WAYLAND_DISPLAY' "$ENV_FILE" \
    && fail "a headless compositor's socket was added to an X11 desktop: $(cat "$ENV_FILE")"
# Xwayland does not count: it can belong to either compositor.
printf 'Xwayland\n' > "$HEADLESS/52/comm"
write_environ "$HEADLESS/52/environ" "WAYLAND_DISPLAY=wayland-0" "DISPLAY=:0"
run_helper "$HEADLESS" "$ENV_FILE"
[[ "$(grep -v '^#' "$ENV_FILE")" == $'WAYLAND_DISPLAY=wayland-1\nDISPLAY=:0' ]] \
    || fail "Xwayland hid the compositor's own socket: $(cat "$ENV_FILE")"
pass "a compositor's socket does not replace the desktop's display"

# ── helper: an existing session.env, and a compositor it may not read ────────

# environ is a socket: test -r says yes and open fails, as in /proc from
# inside a user namespace.
REFUSED="$TMP/refused-proc"
mkdir -p "$REFUSED/60" "$REFUSED/61"
printf 'sway\n' > "$REFUSED/60/comm"
printf 'Xwayland\n' > "$REFUSED/61/comm"
for n in 60 61; do
    (cd "$REFUSED/$n" && python3 -c 'import socket; socket.socket(socket.AF_UNIX).bind("environ")')
    [[ -r "$REFUSED/$n/environ" ]] || fail "test setup: environ is not readable by mode"
done
assert_refusal_logged() {
    [[ "$(grep -c 'not allowed to read the environment of' "$ERR")" == 1 ]] \
        || fail "refused environ was not logged in one line: $(cat "$ERR")"
    if grep -v '^\[session-env\] ' "$ERR" | grep -q .; then
        fail "raw error in the log: $(cat "$ERR")"
    fi
}
OLD_ENV="$TMP/old.env"
printf '%s\n' '# older start' 'WAYLAND_DISPLAY=wayland-1' 'DISPLAY=:0' \
    'XDG_CURRENT_DESKTOP=sway' 'XDG_SESSION_TYPE=wayland' > "$OLD_ENV"

cp "$OLD_ENV" "$ENV_FILE"
run_helper "$REFUSED" "$ENV_FILE"
assert_refusal_logged
grep -q 'environment of Xwayland (pid 61), sway (pid 60)' "$ERR" \
    || fail "refused compositors not named: $(cat "$ERR")"
cmp -s "$OLD_ENV" "$ENV_FILE" || fail "nothing found, but session.env changed: $(cat "$ENV_FILE")"
grep -q 'found no display; kept ' "$ERR" || fail "keeping the file was not logged: $(cat "$ERR")"
grep -q 'wrote ' "$ERR" && fail "a kept file was logged as written: $(cat "$ERR")"
[[ ! -e "$LOG" ]] || fail "kept values were imported as this login's: $(cat "$LOG")"
pass "a refused environ is one log line and keeps session.env"

# Its socket is still known from /proc/locks: used when nothing else names a
# display (a compositor with a file capability), and it wins over the old file.
flock_line 60 wayland-2 > "$REFUSED/locks"
run_helper "$REFUSED" "$ENV_FILE"
[[ "$(grep -v '^#' "$ENV_FILE")" == 'WAYLAND_DISPLAY=wayland-2' ]] \
    || fail "socket of a refused compositor not used: $(cat "$ENV_FILE" "$ERR")"
assert_refusal_logged
run_helper "$REFUSED" "$ENV_FILE" WAYLAND_DISPLAY=wayland-1
grep -qx 'WAYLAND_DISPLAY=wayland-1' "$ENV_FILE" \
    || fail "a socket that may be a nested one beat the environment: $(cat "$ENV_FILE")"
rm -f "$REFUSED/locks"
cp "$OLD_ENV" "$ENV_FILE"
pass "the socket of a refused compositor is the last resort"

run_helper "$TMP/empty-proc" "$ENV_FILE"
cmp -s "$OLD_ENV" "$ENV_FILE" || fail "no compositor, but session.env changed: $(cat "$ENV_FILE")"
grep -q 'not allowed' "$ERR" && fail "refusal logged with nothing refused: $(cat "$ERR")"
pass "no compositor keeps session.env"

# A desktop name without a display does not replace a file that has one,
# and is still imported.
run_helper "$TMP/empty-proc" "$ENV_FILE" XDG_CURRENT_DESKTOP=labwc
cmp -s "$OLD_ENV" "$ENV_FILE" || fail "a file with a display was replaced by one without: $(cat "$ENV_FILE")"
grep -qx -- '--user import-environment XDG_CURRENT_DESKTOP' "$LOG" \
    || fail "import is not just the value found now: $(cat "$LOG" 2>&1)"
pass "session.env with a display is not replaced by one without"

# X11 login after a Wayland login: nothing of the old login stays, whether
# the display comes from the compositor or from the process environment.
XPROC="$TMP/x-proc"
mkdir -p "$XPROC/70"
printf 'cinnamon\n' > "$XPROC/70/comm"
write_environ "$XPROC/70/environ" "DISPLAY=:0" "XDG_SESSION_TYPE=x11"
run_helper "$XPROC" "$ENV_FILE"
[[ "$(grep -v '^#' "$ENV_FILE")" == $'DISPLAY=:0\nXDG_SESSION_TYPE=x11' ]] \
    || fail "X11 login kept values of the Wayland login: $(cat "$ENV_FILE")"
cp "$OLD_ENV" "$ENV_FILE"
run_helper "$REFUSED" "$ENV_FILE" DISPLAY=:1
[[ "$(grep -v '^#' "$ENV_FILE")" == 'DISPLAY=:1' ]] \
    || fail "process environment was mixed with old values: $(cat "$ENV_FILE")"
assert_refusal_logged
# The other session type is known, its display is not.
cp "$OLD_ENV" "$ENV_FILE"
run_helper "$TMP/empty-proc" "$ENV_FILE" XDG_SESSION_TYPE=x11
grep -q 'DISPLAY' "$ENV_FILE" && fail "x11 session kept a Wayland display: $(cat "$ENV_FILE")"
# Old file, then the session type found now, then keep or drop. The old file
# may have no type: only a socket was found for a compositor that refused.
check_kept() {
    local old="$1" type="$2" want="$3" proc="${4:-$TMP/empty-proc}" got=drop
    printf '%b\n' "$old" > "$ENV_FILE"
    cp "$ENV_FILE" "$TMP/before.env"
    run_helper "$proc" "$ENV_FILE" ${type:+XDG_SESSION_TYPE="$type"}
    if cmp -s "$TMP/before.env" "$ENV_FILE"; then got=keep; fi
    [[ "$got" == "$want" ]] \
        || fail "'$old' with type '$type' in ${proc##*/}: $got, want $want: $(cat "$ERR")"
}
check_kept 'WAYLAND_DISPLAY=wayland-0' x11 drop
check_kept 'WAYLAND_DISPLAY=wayland-0' wayland keep
check_kept 'WAYLAND_DISPLAY=wayland-0' tty keep
check_kept 'DISPLAY=:0' wayland drop
check_kept 'DISPLAY=:0' x11 keep
check_kept 'DISPLAY=:0\nXDG_SESSION_TYPE=wayland' wayland keep
check_kept 'DISPLAY=:0\nXDG_SESSION_TYPE=wayland' x11 drop
check_kept 'WAYLAND_DISPLAY=wayland-0\nXDG_SESSION_TYPE=x11' wayland drop
# startx from a text console: the type is tty, but an X server runs.
STARTX="$TMP/startx-proc"
mkdir -p "$STARTX/80"
printf 'Xorg\n' > "$STARTX/80/comm"
write_environ "$STARTX/80/environ" "XDG_SESSION_TYPE=tty"
check_kept 'WAYLAND_DISPLAY=wayland-1\nXDG_SESSION_TYPE=wayland' '' drop "$STARTX"
check_kept 'DISPLAY=:0' '' keep "$STARTX"
# Not when a Wayland compositor runs next to it.
mkdir -p "$STARTX/81"
printf 'sway\n' > "$STARTX/81/comm"
write_environ "$STARTX/81/environ" "XDG_SESSION_TYPE=tty"
check_kept 'WAYLAND_DISPLAY=wayland-1\nXDG_SESSION_TYPE=wayland' '' keep "$STARTX"
pass "a new login does not keep values of the old one"

# A file with nothing usable in it is not worth keeping.
printf '%s\n' '# older start' 'WAYLAND_DISPLAY=bad value' > "$ENV_FILE"
run_helper "$TMP/empty-proc" "$ENV_FILE"
grep -q 'bad value' "$ENV_FILE" && fail "a file with no valid value was kept: $(cat "$ENV_FILE")"
pass "session.env with no valid value is rewritten"

# ── helper: inside a real user namespace ─────────────────────────────────────

# What the oneshot's old sandbox did. A live process named labwc stands in
# for the compositor; only it is in the process table the helper scans.
REAL="$TMP/real-proc"
mkdir -p "$REAL"
mkfifo "$TMP/hold"
# shellcheck disable=SC2016 # expanded by the inner bash
env -i WAYLAND_DISPLAY=wayland-4 XDG_SESSION_TYPE=wayland "$BASH" -c '
    printf labwc > /proc/self/comm
    : > "$1.ready"
    read -rt 60 _ <> "$1"' _ "$TMP/hold" &
LABWC_PID=$!
trap 'kill "$LABWC_PID" 2>/dev/null || true; rm -rf "$TMP"' EXIT
for ((n = 0; n < 100; n++)); do
    [[ -e "$TMP/hold.ready" ]] && break
    sleep 0.1
done
[[ "$(cat "/proc/$LABWC_PID/comm")" == labwc ]] || fail "test setup: no process named labwc"
ln -s "/proc/$LABWC_PID" "$REAL/$LABWC_PID"

rm -f "$ENV_FILE"
run_helper "$REAL" "$ENV_FILE"
grep -qx 'WAYLAND_DISPLAY=wayland-4' "$ENV_FILE" \
    || fail "live environ not read outside a user namespace: $(cat "$ERR")"
pass "a live compositor's environ is read"

# With the same uid inside, as systemd maps it. Ubuntu 24.04 lets an
# unprivileged user make a namespace but not write its uid map.
USERNS=()
if unshare --map-current-user true 2>/dev/null; then
    USERNS=(unshare --map-current-user)
elif unshare --user true 2>/dev/null; then
    USERNS=(unshare --user)
fi
if [[ ${#USERNS[@]} -eq 0 ]]; then
    echo "SKIP: this machine does not allow unprivileged user namespaces;" \
        "the helper was not run inside one" >&2
else
    cp "$OLD_ENV" "$ENV_FILE"
    run_helper "$REAL" "$ENV_FILE" "${USERNS[@]}"
    assert_refusal_logged
    grep -q "environment of labwc (pid $LABWC_PID)" "$ERR" || fail "labwc not named: $(cat "$ERR")"
    cmp -s "$OLD_ENV" "$ENV_FILE" || fail "session.env lost in a user namespace: $(cat "$ENV_FILE")"
    pass "inside a user namespace the refused read keeps session.env (${USERNS[*]})"
fi
kill "$LABWC_PID" 2>/dev/null || true
wait "$LABWC_PID" 2>/dev/null || true

# Restore a recording systemctl for the installer tests. The daemon unit
# reads as running only when FAKE_ACTIVE=1.
cat > "$FAKE_CTL" << EOF
#!/bin/sh
printf '%s\n' "\$*" >> "$LOG"
case "\$*" in
    *is-active*) [ "\${FAKE_ACTIVE-}" = 1 ] || exit 3 ;;
esac
printf 'ENV WAYLAND_DISPLAY=%s\n' "\${WAYLAND_DISPLAY-}" >> "$LOG"
printf 'ENV DISPLAY=%s\n' "\${DISPLAY-}" >> "$LOG"
printf 'ENV XDG_CURRENT_DESKTOP=%s\n' "\${XDG_CURRENT_DESKTOP-}" >> "$LOG"
printf 'ENV XDG_SESSION_TYPE=%s\n' "\${XDG_SESSION_TYPE-}" >> "$LOG"
exit 0
EOF
chmod +x "$FAKE_CTL"

# ── installer: custom PREFIX, compositor fallback, uninstall ─────────────────

stage_pkg() {
    local pkg="$1"
    mkdir -p "$pkg/bin" "$pkg/assets"
    printf '%s\n' '#!/bin/sh' 'echo scuffed-stat-tracker 0.4.4' > "$pkg/bin/scuffed-stat-tracker"
    printf '%s\n' '#!/bin/sh' 'echo stat-tracker-gui' > "$pkg/bin/stat-tracker-gui"
    chmod +x "$pkg/bin/scuffed-stat-tracker" "$pkg/bin/stat-tracker-gui"
    cp "$TEMPLATE" "$UNIT" "$SESSION_UNIT" "$pkg/assets/"
    cp "$INSTALL" "$pkg/install.sh"
    cp "$DIST/install-paths.sh" "$pkg/install-paths.sh"
    cp "$UNINSTALL" "$pkg/uninstall.sh"
    cp "$HELPER" "$UNIT_LIB" "$pkg/"
    chmod +x "$pkg/install.sh" "$pkg/uninstall.sh" "$pkg/import-session-env.sh"
}

run_install() {
    local home="$1" prefix="$2"
    rm -f "$LOG"
    env -u WAYLAND_DISPLAY -u DISPLAY -u XDG_CURRENT_DESKTOP -u XDG_SESSION_TYPE \
        -u XDG_RUNTIME_DIR -u XDG_CONFIG_HOME \
        HOME="$home" \
        PREFIX="$prefix" \
        SCUFFED_PROC_ROOT="$PROC" \
        SCUFFED_SYSTEMCTL="$FAKE_CTL" \
        ${INSTALL_ENV:+"$INSTALL_ENV"} \
        bash "$PKG/install.sh"
}

PKG="$TMP/pkg"
HOME_DIR="$TMP/home-install"
PREFIX="$TMP/opt/scuffed"
stage_pkg "$PKG"
mkdir -p "$HOME_DIR"
run_install "$HOME_DIR" "$PREFIX"

DAEMON_UNIT="$HOME_DIR/.config/systemd/user/scuffed-stat-tracker.service"
SESSION_INSTALLED="$HOME_DIR/.config/systemd/user/scuffed-stat-tracker-session.service"
DAEMON_BIN="$PREFIX/bin/scuffed-stat-tracker"
HELPER_INSTALLED="$PREFIX/lib/scuffed-stat-tracker/import-session-env.sh"

[[ -x "$DAEMON_BIN" ]] || fail "daemon not installed at $DAEMON_BIN"
[[ -x "$HELPER_INSTALLED" ]] || fail "helper not installed at $HELPER_INSTALLED"
[[ -f "$DAEMON_UNIT" ]] || fail "daemon unit missing"
[[ -f "$SESSION_INSTALLED" ]] || fail "session unit missing"

exec_line="$(grep -E '^ExecStart=' "$DAEMON_UNIT" || true)"
[[ "$exec_line" == "ExecStart=$DAEMON_BIN" ]] \
    || fail "ExecStart is not the PREFIX binary. got: ${exec_line:-<missing>} want: ExecStart=$DAEMON_BIN"
grep -q '%h/.local/bin' "$DAEMON_UNIT" \
    && fail "daemon unit still points at %h/.local/bin"
grep -q '^EnvironmentFile=-%h/.config/scuffed-stat-tracker/session.env$' "$DAEMON_UNIT" \
    || fail "EnvironmentFile line missing from daemon unit"
grep -q '^Wants=scuffed-stat-tracker-session.service$' "$DAEMON_UNIT" \
    || fail "daemon unit does not Wants= the session oneshot"

session_exec="$(grep -E '^ExecStart=' "$SESSION_INSTALLED" || true)"
[[ "$session_exec" == "ExecStart=$HELPER_INSTALLED" ]] \
    || fail "session ExecStart is not the installed helper. got: ${session_exec:-<missing>}"
grep -q '%h/.local/lib' "$SESSION_INSTALLED" \
    && fail "session unit still points at %h/.local/lib"

installed_env="$HOME_DIR/.config/scuffed-stat-tracker/session.env"
grep -qx 'WAYLAND_DISPLAY=wayland-1' "$installed_env" \
    || fail "install did not record compositor WAYLAND_DISPLAY. file: $(cat "$installed_env")"
grep -qx 'ENV WAYLAND_DISPLAY=wayland-1' "$LOG" \
    || fail "install did not import WAYLAND_DISPLAY. log: $(cat "$LOG")"

MANIFEST="$PREFIX/share/scuffed-stat-tracker/install-manifest.txt"
grep -qx "$HELPER_INSTALLED" "$MANIFEST" || fail "helper missing from manifest"
grep -qx "$DAEMON_UNIT" "$MANIFEST" || fail "daemon unit missing from manifest"
grep -qx "$SESSION_INSTALLED" "$MANIFEST" || fail "session unit missing from manifest"
assert_daemon_sandbox "$DAEMON_UNIT"
assert_session_unit_has_no_namespace "$SESSION_INSTALLED"
grep -q '%h/.local/share/scuffed-stat-tracker' "$DAEMON_UNIT" \
    || fail "installed daemon unit lost the data-dir ReadWritePaths"
if grep -q '^PrivateTmp=' "$DAEMON_UNIT"; then
    fail "installed daemon unit gained PrivateTmp="
fi
[[ ! -e "$HOME_DIR/.config/systemd/user/scuffed-stat-tracker.service.d/data-dir.conf" ]] \
    || fail "install with no config.toml wrote a data_dir drop-in"
pass "custom PREFIX ExecStart=$DAEMON_BIN"
assert_omp_limit "$DAEMON_UNIT"
pass "installed daemon unit sets OMP_THREAD_LIMIT=1"

# An upgrade over a running daemon restarts it (systemd otherwise keeps the
# old, deleted binary running), after the reload and the session import.
# The unit on disk is the one an alpha.6 install left: no OMP_THREAD_LIMIT.
# The upgrade must write the line before the reload and the restart.
grep -q 'try-restart' "$LOG" && fail "stopped daemon was restarted: $(cat "$LOG")"
sed -i '/OMP_THREAD_LIMIT/d' "$DAEMON_UNIT"
grep -q 'OMP_THREAD_LIMIT' "$DAEMON_UNIT" && fail "could not stage a unit without the limit"
# The session unit on disk is the old one, with the sandbox.
printf '%s\n' 'ProtectSystem=strict' 'PrivateTmp=yes' >> "$SESSION_INSTALLED"
FAKE_ACTIVE=1 run_install "$HOME_DIR" "$PREFIX"
assert_omp_limit "$DAEMON_UNIT"
assert_session_unit_has_no_namespace "$SESSION_INSTALLED"
pass "upgrade replaces a session unit that had the sandbox"
grep -qx -- '--user try-restart scuffed-stat-tracker.service' "$LOG" \
    || fail "running daemon was not restarted: $(cat "$LOG")"
reload_at="$(grep -n -- '--user daemon-reload' "$LOG" | head -1 | cut -d: -f1)"
import_at="$(grep -n -- 'import-environment' "$LOG" | head -1 | cut -d: -f1)"
restart_at="$(grep -n -- 'try-restart' "$LOG" | head -1 | cut -d: -f1)"
[[ -n "$reload_at" && -n "$import_at" && "$reload_at" -lt "$restart_at" && "$import_at" -lt "$restart_at" ]] \
    || fail "restart ran before the reload or the session import: $(cat "$LOG")"
pass "upgrade restarts a running daemon, and only a running one"
pass "upgrade adds OMP_THREAD_LIMIT=1 to a unit that lacked it"

# Autostart on, and the unit stopped by the in-app updater, which then quit
# mid-install. The install starts it again at the end, after the manifest,
# without waiting on the job (--no-block). It must not start a unit the
# player stopped on purpose, a disabled, running or failed unit, a unit
# with no graphical session, or a daemon whose --version check failed.
START_CTL="$TMP/systemctl-start"
cat > "$START_CTL" << EOF
#!/bin/sh
printf '%s\n' "\$*" >> "$LOG"
case "\$*" in
    *is-enabled*) echo "\${FAKE_ENABLED-disabled}"
        [ "\${FAKE_ENABLED-}" = enabled ] || exit 1 ;;
    *"is-active --quiet graphical-session.target"*)
        [ "\${FAKE_SESSION-active}" = active ] || exit 3 ;;
    *is-active*) echo "\${FAKE_STATE-inactive}"
        [ "\${FAKE_STATE-}" = active ] || exit 3 ;;
    *"show --timestamp=unix -p InactiveEnterTimestamp --value"*)
        # systemd before 251 has no unix form.
        if [ -n "\${FAKE_NO_UNIX-}" ]; then
            echo "Unknown timestamp style: unix" >&2
            exit 1
        fi
        echo "\${FAKE_STOPPED_AT-}" ;;
    *"show --timestamp=utc -p InactiveEnterTimestamp --value"*)
        if [ -n "\${FAKE_NO_UTC-}" ]; then
            echo "Unknown timestamp style: utc" >&2
            exit 1
        fi
        echo "\${FAKE_STOPPED_UTC-}" ;;
    *"show -p InactiveEnterTimestamp --value"*)
        echo "\${FAKE_STOPPED_PLAIN-}" ;;
    *" start --no-block "*)
        [ -f "$PREFIX/share/scuffed-stat-tracker/install-manifest.txt" ] \
            && echo "MANIFEST PRESENT AT START" >> "$LOG"
        [ "\${FAKE_START_FAILS-}" = 1 ] && exit 1 ;;
esac
exit 0
EOF
chmod +x "$START_CTL"
NOW="$(date +%s)"
# The updater stopped the tracker a few seconds before bootstrap began.
UPDATE_STOP="@$((NOW - 5))"
run_start_install() {
    rm -f "$LOG" "$PREFIX/share/scuffed-stat-tracker/install-manifest.txt"
    env -u WAYLAND_DISPLAY -u DISPLAY -u XDG_CURRENT_DESKTOP -u XDG_SESSION_TYPE \
        -u XDG_RUNTIME_DIR \
        HOME="$HOME_DIR" \
        PREFIX="$PREFIX" \
        SCUFFED_PROC_ROOT="$PROC" \
        SCUFFED_SYSTEMCTL="$START_CTL" \
        bash "$PKG/install.sh" 2> "$ERR" \
        || fail "install failed: $(cat "$ERR")"
}
START_LINE='--user start --no-block scuffed-stat-tracker.service'
started() { grep -qx -- "$START_LINE" "$LOG"; }
export STAT_TRACKER_BOOTSTRAP_STARTED="$NOW"

FAKE_ENABLED=enabled FAKE_STATE=inactive FAKE_STOPPED_AT="$UPDATE_STOP" run_start_install
started || fail "unit stopped by the update was not started: $(cat "$LOG")"
grep -qx 'MANIFEST PRESENT AT START' "$LOG" || fail "unit was started before the manifest was written"
grep -q 'Starting the tracker service again' "$ERR" || fail "start was not reported: $(cat "$ERR")"
# Stopped 100 s before bootstrap began still counts (slow download start).
FAKE_ENABLED=enabled FAKE_STATE=inactive FAKE_STOPPED_AT="@$((NOW - 100))" run_start_install
started || fail "unit stopped 100 s before the install was not started: $(cat "$LOG")"
pass "install starts a unit the update stopped, without waiting on the job"

# systemd 247-250 (Ubuntu 22.04, Debian 11) has no --timestamp=unix: the
# utc form is read instead, and failing that the default form. systemd
# prints English day names whatever the locale, so the fake does too.
UPDATE_STOP_UTC="$(LC_ALL=C date -ud "@$((NOW - 5))" '+%a %Y-%m-%d %H:%M:%S UTC')"
FAKE_NO_UNIX=1 FAKE_STOPPED_UTC="$UPDATE_STOP_UTC" \
    FAKE_ENABLED=enabled FAKE_STATE=inactive run_start_install
started || fail "no unix timestamp form: the utc form was not used: $(cat "$LOG")"
UPDATE_STOP_PLAIN="$(LC_ALL=C date -d "@$((NOW - 5))" '+%a %Y-%m-%d %H:%M:%S %Z')"
FAKE_NO_UNIX=1 FAKE_NO_UTC=1 FAKE_STOPPED_PLAIN="$UPDATE_STOP_PLAIN" \
    FAKE_ENABLED=enabled FAKE_STATE=inactive run_start_install
started || fail "no unix or utc form: the default form was not used: $(cat "$LOG")"
OLD_STOP_UTC="$(LC_ALL=C date -ud "@$((NOW - 3600))" '+%a %Y-%m-%d %H:%M:%S UTC')"
FAKE_NO_UNIX=1 FAKE_STOPPED_UTC="$OLD_STOP_UTC" \
    FAKE_ENABLED=enabled FAKE_STATE=inactive run_start_install
started && fail "utc form: a stop an hour ago still started the unit: $(cat "$LOG")"
pass "older systemd: the stop time is read from the utc or default form"

FAKE_ENABLED=enabled FAKE_STATE=active FAKE_STOPPED_AT="$UPDATE_STOP" run_start_install
started && fail "running unit was started again: $(cat "$LOG")"
FAKE_ENABLED=disabled FAKE_STATE=inactive FAKE_STOPPED_AT="$UPDATE_STOP" run_start_install
started && fail "disabled unit was started: $(cat "$LOG")"
FAKE_ENABLED=enabled FAKE_STATE=failed FAKE_STOPPED_AT="$UPDATE_STOP" run_start_install
started && fail "failed unit was started: $(cat "$LOG")"
pass "running, disabled and failed units are left alone"

# The player stopped it an hour ago: stays stopped, with one info line.
FAKE_ENABLED=enabled FAKE_STATE=inactive FAKE_STOPPED_AT="@$((NOW - 3600))" run_start_install
started && fail "unit the player stopped an hour ago was started: $(cat "$LOG")"
[[ "$(grep -c 'The tracker service is stopped' "$ERR")" -eq 1 ]] \
    || fail "skipped start did not say so once: $(cat "$ERR")"
# No stop time from systemd (never ran, or an old systemctl).
FAKE_ENABLED=enabled FAKE_STATE=inactive FAKE_STOPPED_AT="" run_start_install
started && fail "unit with no stop time was started: $(cat "$LOG")"
# A stop time after now is not this update's stop.
FAKE_ENABLED=enabled FAKE_STATE=inactive FAKE_STOPPED_AT="@$((NOW + 3600))" run_start_install
started && fail "unit with a stop time in the future was started: $(cat "$LOG")"
# No graphical session (an SSH install with lingering).
FAKE_ENABLED=enabled FAKE_STATE=inactive FAKE_STOPPED_AT="$UPDATE_STOP" FAKE_SESSION=inactive \
    run_start_install
started && fail "unit was started with no graphical session: $(cat "$LOG")"
# A start time with a leading zero is not read as octal (08 is invalid).
STAT_TRACKER_BOOTSTRAP_STARTED=08 FAKE_ENABLED=enabled FAKE_STATE=inactive \
    FAKE_STOPPED_AT="@8" run_start_install
started && fail "start time 08 started the unit: $(cat "$LOG")"
grep -q 'value too great' "$ERR" && fail "start time 08 was read as octal: $(cat "$ERR")"
# A plain ./install.sh (no bootstrap start time) never starts the unit.
STAT_TRACKER_BOOTSTRAP_STARTED='' FAKE_ENABLED=enabled FAKE_STATE=inactive \
    FAKE_STOPPED_AT="$UPDATE_STOP" run_start_install
started && fail "install without a bootstrap start time started the unit: $(cat "$LOG")"
pass "a stop from before the update, no session, or no bootstrap time: not started"

# The player stopped the tracker, then pressed Update now within 2 minutes:
# the app says so (STAT_TRACKER_KEEP_STOPPED=1) and the unit stays stopped,
# though its stop time fits the window. Any other value changes nothing.
STAT_TRACKER_KEEP_STOPPED=1 FAKE_ENABLED=enabled FAKE_STATE=inactive \
    FAKE_STOPPED_AT="$UPDATE_STOP" run_start_install
started && fail "unit the player stopped before the update was started: $(cat "$LOG")"
grep -q 'it was not running when the update began' "$ERR" \
    || fail "kept-stopped skip was not explained: $(cat "$ERR")"
for keep in "" 0; do
    STAT_TRACKER_KEEP_STOPPED="$keep" FAKE_ENABLED=enabled FAKE_STATE=inactive \
        FAKE_STOPPED_AT="$UPDATE_STOP" run_start_install
    started || fail "STAT_TRACKER_KEEP_STOPPED='$keep' kept the unit stopped: $(cat "$LOG")"
done
pass "an update that began with the tracker stopped does not start it"

# The new daemon does not run: do not start it, do not restart it, and do
# not replace the binary already installed. FAKE_STATE=active so a restart
# would be recorded (an inactive unit never reaches try-restart). install.sh
# exits non-zero so the in-app updater does not treat this as success (#953).
cp "$PKG/bin/scuffed-stat-tracker" "$TMP/daemon-good"
live_before="$(cksum "$PREFIX/bin/scuffed-stat-tracker")"
printf '%s\n' '#!/bin/sh' 'exit 1' > "$PKG/bin/scuffed-stat-tracker"
chmod +x "$PKG/bin/scuffed-stat-tracker"
rm -f "$LOG"
set +e
env -u WAYLAND_DISPLAY -u DISPLAY -u XDG_CURRENT_DESKTOP -u XDG_SESSION_TYPE \
    -u XDG_RUNTIME_DIR \
    HOME="$HOME_DIR" \
    PREFIX="$PREFIX" \
    SCUFFED_PROC_ROOT="$PROC" \
    SCUFFED_SYSTEMCTL="$START_CTL" \
    FAKE_ENABLED=enabled FAKE_STATE=active FAKE_STOPPED_AT="$UPDATE_STOP" \
    bash "$PKG/install.sh" 2> "$ERR"
smoke_rc=$?
set -e
cp "$TMP/daemon-good" "$PKG/bin/scuffed-stat-tracker"
chmod +x "$PKG/bin/scuffed-stat-tracker"
[[ "$smoke_rc" -ne 0 ]] || fail "install exited 0 after --version failed: $(cat "$ERR")"
[[ "$(cksum "$PREFIX/bin/scuffed-stat-tracker")" == "$live_before" ]] \
    || fail "installed daemon was replaced after --version failed"
started && fail "unit was started after the --version check failed: $(cat "$LOG")"
if [[ -f "$LOG" ]] && grep -q 'try-restart' "$LOG"; then
    fail "tracker was restarted after --version failed: $(cat "$LOG")"
fi
grep -q 'nothing already installed was replaced' "$ERR" \
    || fail "failed --version was not explained: $(cat "$ERR")"
if grep -q 'Installation complete' "$ERR"; then
    fail "failed --version reported Installation complete: $(cat "$ERR")"
fi
pass "a daemon that fails --version is not started, not restarted, and not installed"

FAKE_ENABLED=enabled FAKE_STATE=inactive FAKE_STOPPED_AT="$UPDATE_STOP" FAKE_START_FAILS=1 \
    run_start_install
started || fail "start was not tried: $(cat "$LOG")"
grep -q 'did not start' "$ERR" || fail "failed start was not reported: $(cat "$ERR")"
grep -q 'Installation complete' "$ERR" || fail "failed start cut the install short: $(cat "$ERR")"
pass "a failed start warns and the install still completes"

# A closed stderr (the app that ran the update quit) must not stop the
# install part way: the binaries, the manifest and the start still happen.
rm -f "$LOG" "$PREFIX/share/scuffed-stat-tracker/install-manifest.txt"
set +e
# shellcheck disable=SC2016 # $1 is expanded by the inner bash
env -u WAYLAND_DISPLAY -u DISPLAY -u XDG_CURRENT_DESKTOP -u XDG_SESSION_TYPE \
    -u XDG_RUNTIME_DIR \
    HOME="$HOME_DIR" PREFIX="$PREFIX" SCUFFED_PROC_ROOT="$PROC" \
    SCUFFED_SYSTEMCTL="$START_CTL" FAKE_ENABLED=enabled FAKE_STATE=inactive \
    FAKE_STOPPED_AT="$UPDATE_STOP" \
    bash -c 'sleep 0.3; exec bash "$1"' _ "$PKG/install.sh" 2>&1 | true
set -e
[[ -f "$PREFIX/share/scuffed-stat-tracker/install-manifest.txt" ]] \
    || fail "install died on a closed stderr before the manifest"
started || fail "install died on a closed stderr before the start: $(cat "$LOG")"
pass "install survives a closed stderr"
unset STAT_TRACKER_BOOTSTRAP_STARTED

# The source-build installer (crates/stat-tracker/install.sh) has the same
# restart call. Stage it in a fake repo whose `cargo` writes stub binaries.
SRC_REPO="$TMP/src-repo"
mkdir -p "$SRC_REPO/crates/stat-tracker" "$TMP/fake-bin"
cp "$ROOT/install.sh" "$SRC_REPO/crates/stat-tracker/install.sh"
cp -r "$ROOT/dist" "$ROOT/assets" "$SRC_REPO/crates/stat-tracker/"
cat > "$TMP/fake-bin/cargo" << FAKECARGO
#!/bin/sh
mkdir -p "$SRC_REPO/target/release"
for b in scuffed-stat-tracker stat-tracker-gui; do
    printf '%s\n' '#!/bin/sh' "echo \$b 0.0.0" > "$SRC_REPO/target/release/\$b"
    chmod +x "$SRC_REPO/target/release/\$b"
done
FAKECARGO
chmod +x "$TMP/fake-bin/cargo"
run_source_install() {
    rm -f "$LOG"
    env -u WAYLAND_DISPLAY -u DISPLAY -u XDG_CURRENT_DESKTOP -u XDG_SESSION_TYPE \
        -u XDG_RUNTIME_DIR \
        PATH="$TMP/fake-bin:$PATH" \
        HOME="$1" \
        PREFIX="$2" \
        SCUFFED_PROC_ROOT="$PROC" \
        SCUFFED_SYSTEMCTL="$FAKE_CTL" \
        bash "$SRC_REPO/crates/stat-tracker/install.sh" > /dev/null 2>&1 \
        || fail "source install failed"
}
SRC_HOME="$TMP/home-src"
mkdir -p "$SRC_HOME"
run_source_install "$SRC_HOME" "$TMP/opt/src"
assert_omp_limit "$SRC_HOME/.config/systemd/user/scuffed-stat-tracker.service"
pass "source-build install sets OMP_THREAD_LIMIT=1 in the unit"
grep -q 'try-restart' "$LOG" && fail "source install restarted a stopped daemon: $(cat "$LOG")"
FAKE_ACTIVE=1 run_source_install "$SRC_HOME" "$TMP/opt/src"
grep -qx -- '--user try-restart scuffed-stat-tracker.service' "$LOG" \
    || fail "source install did not restart a running daemon: $(cat "$LOG")"
reload_at="$(grep -n -- '--user daemon-reload' "$LOG" | head -1 | cut -d: -f1)"
import_at="$(grep -n -- 'import-environment' "$LOG" | head -1 | cut -d: -f1)"
restart_at="$(grep -n -- 'try-restart' "$LOG" | head -1 | cut -d: -f1)"
[[ -n "$reload_at" && -n "$import_at" && "$reload_at" -lt "$restart_at" && "$import_at" -lt "$restart_at" ]] \
    || fail "source install restarted before the reload or the session import: $(cat "$LOG")"
pass "source-build install restarts a running daemon, and only a running one"

# Spaced PREFIX is quoted in the unit.
PREFIX_SPACE="$TMP/my prefix"
HOME_SPACE="$TMP/home-space"
mkdir -p "$HOME_SPACE"
run_install "$HOME_SPACE" "$PREFIX_SPACE"
space_unit="$HOME_SPACE/.config/systemd/user/scuffed-stat-tracker.service"
space_exec="$(grep -E '^ExecStart=' "$space_unit" || true)"
want_space="ExecStart=\"$PREFIX_SPACE/bin/scuffed-stat-tracker\""
[[ "$space_exec" == "$want_space" ]] \
    || fail "spaced PREFIX ExecStart not quoted. got: ${space_exec:-<missing>} want: $want_space"
pass "spaced PREFIX ExecStart quoted"

# systemd itself finds the program when the path has `%` and `$` in it.
if command -v systemd-analyze > /dev/null 2>&1 \
    && printf '[Service]\nExecStart=/bin/true\n' > "$TMP/probe.service" \
    && systemd-analyze verify "$TMP/probe.service" > /dev/null 2>&1; then
    ODD_BIN="$TMP/50%h \$HOME/bin/scuffed-stat-tracker"
    mkdir -p "$(dirname "$ODD_BIN")"
    cp /bin/true "$ODD_BIN"
    printf '[Service]\nExecStart=/bin/true\n' > "$TMP/odd.src"
    install_systemd_unit "$TMP/odd.src" "$TMP/odd.service" "$ODD_BIN"
    systemd-analyze verify "$TMP/odd.service" > "$ERR" 2>&1 \
        || fail "systemd does not find a program in a folder with % and \$: $(cat "$ERR")"
    pass "systemd starts a program from a folder with % and \$ in its name"
fi

# Relative PREFIX becomes an absolute ExecStart.
REL_HOME="$TMP/home-rel"
mkdir -p "$REL_HOME"
(
    cd "$TMP"
    rm -f "$LOG"
    env -u WAYLAND_DISPLAY -u DISPLAY -u XDG_CURRENT_DESKTOP -u XDG_SESSION_TYPE \
        HOME="$REL_HOME" \
        PREFIX="rel-prefix" \
        SCUFFED_PROC_ROOT="$PROC" \
        SCUFFED_SYSTEMCTL="$FAKE_CTL" \
        bash "$PKG/install.sh"
)
rel_unit="$REL_HOME/.config/systemd/user/scuffed-stat-tracker.service"
rel_abs="$TMP/rel-prefix/bin/scuffed-stat-tracker"
rel_exec="$(grep -E '^ExecStart=' "$rel_unit" || true)"
[[ "$rel_exec" == "ExecStart=$rel_abs" ]] \
    || fail "relative PREFIX ExecStart not absolute. got: ${rel_exec:-<missing>}"
pass "relative PREFIX ExecStart=$rel_abs"

# Uninstall removes the unit, the session unit, and the helper. It must not
# call the real systemctl (SCUFFED_SYSTEMCTL).
env -u WAYLAND_DISPLAY \
    HOME="$HOME_DIR" \
    PREFIX="$PREFIX" \
    SCUFFED_SYSTEMCTL="$FAKE_CTL" \
    bash "$PKG/uninstall.sh" --yes
[[ ! -e "$DAEMON_UNIT" ]] || fail "daemon unit survived uninstall"
[[ ! -e "$SESSION_INSTALLED" ]] || fail "session unit survived uninstall"
[[ ! -e "$HELPER_INSTALLED" ]] || fail "helper survived uninstall"
pass "uninstall removes unit, session unit, and helper"

# SKIP_INTEGRATION must not install units or invoke systemctl.
rm -f "$LOG"
SKIP_HOME="$TMP/home-skip"
SKIP_PREFIX="$TMP/prefix-skip"
mkdir -p "$SKIP_HOME"
env -u WAYLAND_DISPLAY -u DISPLAY -u XDG_CURRENT_DESKTOP -u XDG_SESSION_TYPE \
    HOME="$SKIP_HOME" \
    PREFIX="$SKIP_PREFIX" \
    SKIP_INTEGRATION=1 \
    SCUFFED_PROC_ROOT="$PROC" \
    SCUFFED_SYSTEMCTL="$FAKE_CTL" \
    bash "$PKG/install.sh"
[[ ! -e "$SKIP_HOME/.config/systemd/user/scuffed-stat-tracker.service" ]] \
    || fail "SKIP_INTEGRATION installed the daemon unit"
[[ ! -e "$SKIP_PREFIX/lib/scuffed-stat-tracker/import-session-env.sh" ]] \
    || fail "SKIP_INTEGRATION installed the helper"
[[ ! -e "$LOG" ]] || fail "SKIP_INTEGRATION invoked systemctl: $(cat "$LOG")"
pass "SKIP_INTEGRATION leaves systemd alone"

# Custom data_dir outside the three ReadWritePaths gets a drop-in, and
# uninstall removes it via the manifest. A path the unit already covers
# does not. A hand-edited drop-in (no marker) is left alone.
DROP_HOME="$TMP/home-drop"
DROP_PREFIX="$TMP/prefix-drop"
mkdir -p "$DROP_HOME/.config/scuffed-stat-tracker"
printf '%s\n' 'data_dir = "/var/lib/scuffed-outside"' \
    > "$DROP_HOME/.config/scuffed-stat-tracker/config.toml"
run_install "$DROP_HOME" "$DROP_PREFIX"
DROP="$DROP_HOME/.config/systemd/user/scuffed-stat-tracker.service.d/data-dir.conf"
[[ -f "$DROP" ]] || fail "custom data_dir did not write a drop-in"
grep -q 'scuffed-stat-tracker data_dir drop-in' "$DROP" \
    || fail "drop-in marker missing: $(cat "$DROP")"
grep -qx 'ReadWritePaths=-/var/lib/scuffed-outside' "$DROP" \
    || fail "drop-in token wrong: $(cat "$DROP")"
DROP_UNIT="$DROP_HOME/.config/systemd/user/scuffed-stat-tracker.service"
if grep -q '^PrivateDevices=' "$DROP_UNIT" || grep -q '^DeviceAllow=' "$DROP_UNIT"; then
    fail "data_dir install added a device policy"
fi
DROP_MANIFEST="$DROP_PREFIX/share/scuffed-stat-tracker/install-manifest.txt"
grep -qx "$DROP" "$DROP_MANIFEST" || fail "drop-in missing from manifest: $(cat "$DROP_MANIFEST")"

# An update that cannot read the config keeps the drop-in, or the tracker
# cannot write its data. An old python3 has no tomllib.
DROP_CFG="$DROP_HOME/.config/scuffed-stat-tracker/config.toml"
assert_drop_kept() {
    grep -qx 'ReadWritePaths=-/var/lib/scuffed-outside' "$DROP" 2>/dev/null \
        || fail "$1: the drop-in was not kept"
    grep -qx "$DROP" "$DROP_MANIFEST" || fail "$1: the drop-in is not in the manifest"
}
mkdir -p "$TMP/no-tomllib"
echo 'raise ImportError("no tomllib")' > "$TMP/no-tomllib/tomllib.py"
rm -f "$DROP_MANIFEST"
OLD_PYTHON="PYTHONPATH=$TMP/no-tomllib"
INSTALL_ENV="$OLD_PYTHON" run_install "$DROP_HOME" "$DROP_PREFIX"
assert_drop_kept "python3 without tomllib"
printf '%s\n' 'data_dir = "/var/lib/scuffed-outside' > "$DROP_CFG"
for py in "" "$OLD_PYTHON"; do
    rm -f "$DROP_MANIFEST"
    INSTALL_ENV="$py" run_install "$DROP_HOME" "$DROP_PREFIX" 2> "$ERR"
    assert_drop_kept "config that does not parse"
    grep -q "could not read data_dir from $DROP_CFG" "$ERR" || fail "kept drop-in not explained: $(cat "$ERR")"
    grep -q 'Custom data_dir is outside' "$ERR" && fail "install claims it wrote a drop-in it only kept"
done
# With no drop-in to keep, the member still hears about it.
mv "$DROP" "$TMP/drop.saved"
run_install "$DROP_HOME" "$DROP_PREFIX" 2> "$ERR"
grep -q "could not read data_dir from $DROP_CFG" "$ERR" || fail "unread config not named: $(cat "$ERR")"
[[ ! -e "$DROP" ]] || fail "a drop-in was written from a config that was not read"
mkdir -p "$(dirname "$DROP")"
mv "$TMP/drop.saved" "$DROP"
# The config the tracker reads is the one in XDG_CONFIG_HOME.
printf '%s\n' 'capture_mode = "auto"' > "$DROP_CFG"
mkdir -p "$TMP/xdg/scuffed-stat-tracker"
printf '%s\n' 'data_dir = "/var/lib/scuffed-outside"' > "$TMP/xdg/scuffed-stat-tracker/config.toml"
INSTALL_ENV="XDG_CONFIG_HOME=$TMP/xdg" run_install "$DROP_HOME" "$DROP_PREFIX"
assert_drop_kept "config in XDG_CONFIG_HOME"
# Or this shell has the variable and the service does not.
printf '%s\n' 'data_dir = "/var/lib/scuffed-outside"' > "$DROP_CFG"
printf '%s\n' 'capture_mode = "auto"' > "$TMP/xdg/scuffed-stat-tracker/config.toml"
INSTALL_ENV="XDG_CONFIG_HOME=$TMP/xdg" run_install "$DROP_HOME" "$DROP_PREFIX"
assert_drop_kept "config in ~/.config with XDG_CONFIG_HOME set"
printf '%s\n' 'data_dir = "/var/lib/scuffed-xdg"' > "$TMP/xdg/scuffed-stat-tracker/config.toml"
INSTALL_ENV="XDG_CONFIG_HOME=$TMP/xdg" run_install "$DROP_HOME" "$DROP_PREFIX"
assert_drop_kept "a folder in both configs"
grep -qx 'ReadWritePaths=-/var/lib/scuffed-xdg' "$DROP" || fail "the XDG_CONFIG_HOME folder is missing: $(cat "$DROP")"
pass "a data_dir drop-in is kept when the config cannot be read"
printf '%s\n' 'capture_mode = "auto"' > "$DROP_CFG"
# A config that was read and uses the default folder removes it.
run_install "$DROP_HOME" "$DROP_PREFIX"
[[ ! -e "$DROP" ]] || fail "back on the default folder, but the drop-in stayed"
write_drop() {
    printf '%s\n' 'data_dir = "/var/lib/scuffed-outside"' > "$DROP_CFG"
    run_install "$DROP_HOME" "$DROP_PREFIX"
    [[ -f "$DROP" ]] || fail "drop-in was not written again"
}
write_drop
rm -f "$DROP_CFG"
run_install "$DROP_HOME" "$DROP_PREFIX"
[[ ! -e "$DROP" ]] || fail "no config means the default folder, but the drop-in stayed"
write_drop
printf 'data_dir = "%s/.local/share/scuffed-stat-tracker"\n' "$DROP_HOME" > "$DROP_CFG"
INSTALL_ENV="$OLD_PYTHON" run_install "$DROP_HOME" "$DROP_PREFIX"
[[ ! -e "$DROP" ]] || fail "back on the default folder with an old python3, but the drop-in stayed"
write_drop
pass "a config that uses the default folder, or no config, removes the drop-in"

# Without tomllib the line is read as text. Each case: config, then the
# answer ("none", "unread" or a path).
text_case() {
    local got status=0
    printf '%b' "$1" > "$TMP/text.toml"
    got="$(data_dir_from_config_text "$TMP/text.toml")" || status=$?
    case "$status" in 2) got=unread ;; 3) got=none ;; esac
    [[ "$got" == "$2" ]] || fail "read as text, expected $2, got $got: $1"
}
text_case 'data_dir = "/a b/#c/" # note\n[sync]\n' '/a b/#c'
text_case "  data_dir='/a'\\r\\n" /a
text_case 'data_dir = "rel/a"\n' none
text_case '# data_dir = "/a"\nreader = "new"\n' none
text_case '' none
text_case 'data_dir = "/a\\\\b"\n' unread
text_case '"data_dir" = "/a"\n' unread
text_case 'data_dir = """/a"""\n' unread
text_case 'x = [\n["a"],\n]\ndata_dir = "/a"\n' unread
pass "data_dir is read without tomllib, or reported as not readable"
env -u WAYLAND_DISPLAY \
    HOME="$DROP_HOME" \
    PREFIX="$DROP_PREFIX" \
    SCUFFED_SYSTEMCTL="$FAKE_CTL" \
    bash "$PKG/uninstall.sh" --yes
[[ ! -e "$DROP" ]] || fail "drop-in survived uninstall"
pass "custom data_dir drop-in is installed and uninstalled"

SPACE_HOME="$TMP/home-spacedir"
SPACE_PREFIX="$TMP/prefix-spacedir"
mkdir -p "$SPACE_HOME/.config/scuffed-stat-tracker"
printf '%s\n' 'data_dir = "/var/lib/scuffed stats"' \
    > "$SPACE_HOME/.config/scuffed-stat-tracker/config.toml"
run_install "$SPACE_HOME" "$SPACE_PREFIX"
SPACE_DROP="$SPACE_HOME/.config/systemd/user/scuffed-stat-tracker.service.d/data-dir.conf"
grep -qx 'ReadWritePaths="-/var/lib/scuffed stats"' "$SPACE_DROP" \
    || fail "spaced data_dir drop-in not quoted: $(cat "$SPACE_DROP")"
pass "spaced data_dir drop-in is quoted"

COV_HOME="$TMP/home-covered"
COV_PREFIX="$TMP/prefix-covered"
mkdir -p "$COV_HOME/.config/scuffed-stat-tracker"
printf 'data_dir = "%s/.local/share/scuffed-stat-tracker/extra"\n' "$COV_HOME" \
    > "$COV_HOME/.config/scuffed-stat-tracker/config.toml"
run_install "$COV_HOME" "$COV_PREFIX"
[[ ! -e "$COV_HOME/.config/systemd/user/scuffed-stat-tracker.service.d/data-dir.conf" ]] \
    || fail "covered data_dir still wrote a drop-in"
pass "covered data_dir does not get a drop-in"

REL_CFG_HOME="$TMP/home-relcfg"
REL_CFG_PREFIX="$TMP/prefix-relcfg"
mkdir -p "$REL_CFG_HOME/.config/scuffed-stat-tracker"
printf '%s\n' 'data_dir = "relative/stats"' \
    > "$REL_CFG_HOME/.config/scuffed-stat-tracker/config.toml"
run_install "$REL_CFG_HOME" "$REL_CFG_PREFIX"
[[ ! -e "$REL_CFG_HOME/.config/systemd/user/scuffed-stat-tracker.service.d/data-dir.conf" ]] \
    || fail "relative data_dir wrote a drop-in"
pass "relative data_dir is not written into the unit"

FOREIGN="$TMP/foreign-systemd"
FOREIGN_HOME="$TMP/foreign-home"
mkdir -p "$FOREIGN/scuffed-stat-tracker.service.d" \
    "$FOREIGN_HOME/.config/scuffed-stat-tracker"
FOREIGN_DROP="$FOREIGN/scuffed-stat-tracker.service.d/data-dir.conf"
printf '%s\n' '# hand edited' '[Service]' 'ReadWritePaths=-/keep/me' > "$FOREIGN_DROP"
printf '%s\n' 'data_dir = "/var/lib/scuffed-outside"' \
    > "$FOREIGN_HOME/.config/scuffed-stat-tracker/config.toml"
install_data_dir_dropin "$FOREIGN" "$FOREIGN_HOME"
grep -qx 'ReadWritePaths=-/keep/me' "$FOREIGN_DROP" \
    || fail "hand-edited drop-in was replaced: $(cat "$FOREIGN_DROP")"
pass "hand-edited data_dir drop-in is left alone"

echo "all systemd session-env checks passed"
