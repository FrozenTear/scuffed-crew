#!/usr/bin/env bash
# systemd OnFailure= target. Ping /fail on one URL.
# backup.sh writes SCUFFED_BACKUP_OK (default /run/scuffed-crew/backup.ok)
# only after the backup itself succeeded. A later restore-check failure must
# not flip the backup healthcheck.
set -u
set +x

ping_one() {
    local url="$1"
    local esc
    [[ -n "${url}" ]] || return 0
    esc="$(printf '%s' "${url}" | sed 's/\\/\\\\/g; s/"/\\"/g')"
    printf 'url = "%s"\n' "${esc}" | curl -fsS --retry 3 --max-time 10 -K - -o /dev/null || true
}

ok_marker="${SCUFFED_BACKUP_OK:-/run/scuffed-crew/backup.ok}"
if [[ -f "${ok_marker}" ]]; then
    if [[ -n "${HEALTHCHECKS_RESTORE_URL:-}" ]]; then
        ping_one "${HEALTHCHECKS_RESTORE_URL}/fail"
    fi
elif [[ -n "${HEALTHCHECKS_URL:-}" ]]; then
    ping_one "${HEALTHCHECKS_URL}/fail"
fi
