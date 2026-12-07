#!/usr/bin/env bash
# systemd OnFailure= target. Pings /fail for the backup and the restore
# check. The URLs go to curl on stdin, not argv. A missing URL is skipped.
set -u
set +x

ping_one() {
    local url="$1"
    local esc
    [[ -n "${url}" ]] || return 0
    esc="$(printf '%s' "${url}" | sed 's/\\/\\\\/g; s/"/\\"/g')"
    printf 'url = "%s"\n' "${esc}" | curl -fsS --retry 3 --max-time 10 -K - -o /dev/null || true
}

if [[ -n "${HEALTHCHECKS_URL:-}" ]]; then
    ping_one "${HEALTHCHECKS_URL}/fail"
fi
if [[ -n "${HEALTHCHECKS_RESTORE_URL:-}" ]]; then
    ping_one "${HEALTHCHECKS_RESTORE_URL}/fail"
fi
