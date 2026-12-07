#!/usr/bin/env bash
# Scuffed Crew interactive restore from a restic backup.
#
# Restores the snapshot, installs data/secrets.env (including ENCRYPTION_KEY)
# when the host key is missing or different, and checks the key against the
# snapshot fingerprint BEFORE the app may start. The check exits non-zero if
# ENCRYPTION_KEY is missing or does not match.
#
# Usage:
#   ./scripts/restore.sh [snapshot-id]
#
# Reads /etc/scuffed-crew/backup.env when the variables below are not already
# set. SFTP_COMMAND, when set, is passed to every restic call as one
# -o sftp.command= argument. Leave it unset for s3, b2, and rest.
#
# Environment (required):
#   RESTIC_REPOSITORY       Off-host restic repo (local paths need BACKUP_ALLOW_LOCAL_REPO=1)
#   RESTIC_PASSWORD         or RESTIC_PASSWORD_FILE (mode 600, outside the repo)
#   SFTP_COMMAND            Optional ssh command for an sftp: repository
#
# The timer keeps RESTIC_PASSWORD on the host. Recovery after the host is gone
# uses the off-host repository plus the password-manager copies of
# RESTIC_PASSWORD and ENCRYPTION_KEY. A new host also needs a new SFTP key
# authorized on Soot before restic can open the repository.
#
# Environment (optional):
#   SCUFFED_SECRETS_FILE
#       Destination secrets path (default: <repo>/data/secrets.env)
#   SCUFFED_RESTORE_INSTALL_SECRETS=1
#       Non-interactive: install the snapshot's secrets.env over the
#       destination when the key is missing or does not match, then re-check.

set -euo pipefail
# A parent `bash -x` would print secret assignments. Tracing stays off.
set +x

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT="$(cd "${SCRIPT_DIR}/.." && pwd)"
# shellcheck source=lib/encryption-key.sh
source "${SCRIPT_DIR}/lib/encryption-key.sh"
# shellcheck source=lib/restic-access.sh
source "${SCRIPT_DIR}/lib/restic-access.sh"

# Reads /etc/scuffed-crew/backup.env when RESTIC_* and SFTP_COMMAND are unset.
apply_backup_env_file
load_restic_access

SECRETS_DEST="${SCUFFED_SECRETS_FILE:-${ROOT}/data/secrets.env}"
DO_IMPORT=0
SNAPSHOT=""
while [[ $# -gt 0 ]]; do
    case "$1" in
        --import)
            DO_IMPORT=1
            shift
            ;;
        *)
            SNAPSHOT="$1"
            shift
            ;;
    esac
done

if [[ -z "${SNAPSHOT}" ]]; then
    echo "Available snapshots:"
    echo
    restic_invoke snapshots --tag scuffed-crew
    echo
    read -rp "Enter snapshot ID to restore (or 'latest'): " SNAPSHOT
fi

if [[ -z "${SNAPSHOT}" ]]; then
    echo "No snapshot selected. Aborting."
    exit 1
fi

RESTORE_DIR="$(mktemp -d)"
echo "Restoring snapshot '${SNAPSHOT}' to ${RESTORE_DIR}..."

# latest without --tag would restore some other repository snapshot.
if [[ "${SNAPSHOT}" == "latest" ]]; then
    restic_invoke restore latest --tag scuffed-crew --target "${RESTORE_DIR}"
else
    restic_invoke restore "${SNAPSHOT}" --tag scuffed-crew --target "${RESTORE_DIR}"
fi

echo
echo "Restored files:"
find "${RESTORE_DIR}" -type f | head -20 || true
echo

# Prefer the secrets.env that sits beside the fingerprint written by backup.sh.
FP_FILE=""
while IFS= read -r candidate; do
    FP_FILE="${candidate}"
    break
done < <(find "${RESTORE_DIR}" -name 'encryption-key.fingerprint' -type f)

SNAP_SECRETS=""
if [[ -n "${FP_FILE}" && -f "$(dirname "${FP_FILE}")/secrets.env" ]]; then
    SNAP_SECRETS="$(dirname "${FP_FILE}")/secrets.env"
fi
if [[ -z "${SNAP_SECRETS}" ]]; then
    while IFS= read -r candidate; do
        SNAP_SECRETS="${candidate}"
        break
    done < <(find "${RESTORE_DIR}" -name 'secrets.env' -type f)
fi

install_snapshot_secrets() {
    if [[ -z "${SNAP_SECRETS}" || ! -f "${SNAP_SECRETS}" ]]; then
        echo "error: snapshot has no secrets.env to install" >&2
        return 1
    fi
    mkdir -p "$(dirname "${SECRETS_DEST}")"
    install -m 600 "${SNAP_SECRETS}" "${SECRETS_DEST}"
    echo "Installed backup secrets to ${SECRETS_DEST} (mode 600)."
    echo "Do not start the app until the encryption-key check succeeds."
}

if [[ -z "${FP_FILE}" || -z "${SNAP_SECRETS}" ]]; then
    echo "error: this snapshot has no secrets.env / encryption-key fingerprint." >&2
    echo "  Backups taken before secrets were included cannot prove which ENCRYPTION_KEY sealed the data." >&2
    echo "  Put the original data/secrets.env in place, then run scripts/check-restore-key.sh." >&2
    echo "  Do not start the app until that check succeeds." >&2
    EXPORT_FILE="$(find "${RESTORE_DIR}" -name '*.surql' -type f | head -1 || true)"
    if [[ -n "${EXPORT_FILE}" ]]; then
        echo "  Logical export left unrestored: ${EXPORT_FILE}" >&2
    fi
    echo "  Restored files remain in ${RESTORE_DIR}" >&2
    exit 1
fi

echo "Checking ENCRYPTION_KEY in ${SECRETS_DEST} against this snapshot..."
echo "Stop the app. Secrets must match before it starts."
if ! check_restored_encryption_key "${SECRETS_DEST}" "${FP_FILE}"; then
    echo
    echo "The app must not start until ${SECRETS_DEST} holds the ENCRYPTION_KEY from this backup."
    install_now=0
    if [[ "${SCUFFED_RESTORE_INSTALL_SECRETS:-}" == "1" ]]; then
        install_now=1
    elif [[ -t 0 ]]; then
        if [[ -f "${SECRETS_DEST}" ]]; then
            read -rp "Replace ${SECRETS_DEST} with the backup's secrets.env? (y/N): " CONFIRM
            [[ "${CONFIRM}" =~ ^[Yy]$ ]] && install_now=1
        else
            read -rp "Install the backup's secrets.env to ${SECRETS_DEST} before starting the app? (Y/n): " CONFIRM
            [[ ! "${CONFIRM}" =~ ^[Nn]$ ]] && install_now=1
        fi
    else
        echo "error: not a terminal. Re-run with SCUFFED_RESTORE_INSTALL_SECRETS=1 to install the backup secrets, or copy them yourself and re-run scripts/check-restore-key.sh." >&2
        echo "  Restored files remain in ${RESTORE_DIR}" >&2
        exit 1
    fi
    if [[ "${install_now}" -ne 1 ]]; then
        echo "error: encryption key was not installed. Do not start the app." >&2
        echo "  Restored files remain in ${RESTORE_DIR}" >&2
        exit 1
    fi
    install_snapshot_secrets
    echo
    if ! check_restored_encryption_key "${SECRETS_DEST}" "${FP_FILE}"; then
        echo "error: encryption key still does not match after installing backup secrets." >&2
        echo "  Do not start the app. Restored files remain in ${RESTORE_DIR}" >&2
        exit 1
    fi
fi

echo
echo "Encryption key matches. Secrets are in ${SECRETS_DEST}."
echo "Do not start site-server until the import below has finished."
echo "First boot seeds rows such as bootstrap_lock:setup, and the export's INSERT then fails on those ids."

# Read one assignment from an env file. No shell execution. Quotes are stripped.
read_env_assignment() {
    local file="$1"
    local key="$2"
    local line val
    [[ -f "${file}" ]] || return 1
    while IFS= read -r line || [[ -n "${line}" ]]; do
        line="${line%$'\r'}"
        [[ "${line}" =~ ^[[:space:]]*# ]] && continue
        if [[ "${line}" =~ ^[[:space:]]*${key}=(.*)$ ]]; then
            val="${BASH_REMATCH[1]}"
            val="${val#"${val%%[![:space:]]*}"}"
            val="${val%"${val##*[![:space:]]}"}"
            if (( ${#val} >= 2 )); then
                local first="${val:0:1}" last="${val: -1}"
                if [[ "${first}" == "${last}" && ( "${first}" == '"' || "${first}" == "'" ) ]]; then
                    val="${val:1:${#val}-2}"
                fi
            fi
            printf '%s' "${val}"
            return 0
        fi
    done < "${file}"
    return 1
}

# Import only while site-server is stopped, into the surrealdb container on
# the compose network. The root password is the one just installed from the
# snapshot. It is passed to curl on stdin.
import_via_compose_network() {
    local file="$1"
    local site="${SCUFFED_SITE_CONTAINER:-scuffed-crew_site-server_1}"
    local db_name="${SCUFFED_DB_CONTAINER:-scuffed-crew-surrealdb-1}"
    local running ip user pass u p
    running="$(podman inspect -f '{{.State.Running}}' "${site}" 2>/dev/null || true)"
    if [[ "${running}" == "true" ]]; then
        echo "error: ${site} is running. Stop site-server before the import." >&2
        echo "  Leave surrealdb running. Do not import through site-server." >&2
        return 1
    fi
    ip="$(podman inspect -f '{{range .NetworkSettings.Networks}}{{.IPAddress}} {{end}}' "${db_name}" 2>/dev/null | awk '{print $1}')" || true
    if [[ -z "${ip}" ]]; then
        echo "error: ${db_name} has no compose-network address. Start only surrealdb, on an empty volume, with the restored secrets." >&2
        return 1
    fi
    user="$(read_env_assignment "${SECRETS_DEST}" SURREALDB_USER || true)"
    pass="$(read_env_assignment "${SECRETS_DEST}" SURREALDB_PASSWORD || true)"
    [[ -n "${user}" ]] || user="${SURREALDB_USER:-root}"
    if [[ -z "${pass}" ]]; then
        echo "error: ${SECRETS_DEST} has no SURREALDB_PASSWORD. Install the snapshot secrets before starting surrealdb." >&2
        return 1
    fi
    SURREAL_NS="$(read_env_assignment "${SECRETS_DEST}" SURREALDB_NS || true)"
    SURREAL_DB="$(read_env_assignment "${SECRETS_DEST}" SURREALDB_DB || true)"
    [[ -n "${SURREAL_NS}" ]] || SURREAL_NS="${SURREALDB_NS:-scuffed_crew}"
    [[ -n "${SURREAL_DB}" ]] || SURREAL_DB="${SURREALDB_DB:-main}"
    echo "Importing ${file} into ${db_name} at ${ip}:8000. site-server is stopped."
    u="$(printf '%s' "${user}" | sed 's/\\/\\\\/g; s/"/\\"/g')"
    p="$(printf '%s' "${pass}" | sed 's/\\/\\\\/g; s/"/\\"/g')"
    unset pass
    printf 'user = "%s:%s"\n' "${u}" "${p}" | curl -sS -f -K - \
        -H "surreal-ns: ${SURREAL_NS}" \
        -H "surreal-db: ${SURREAL_DB}" \
        -H "Accept: application/json" \
        -H "Content-Type: application/octet-stream" \
        --data-binary @"${file}" \
        --max-time 600 \
        "http://${ip}:8000/import"
    unset u p
}

EXPORT_FILE=$(find "${RESTORE_DIR}" -name '*.surql' -type f | head -1 || true)
if [[ -n "${EXPORT_FILE}" ]]; then
    echo "Found logical export: ${EXPORT_FILE}"
fi
if [[ "${DO_IMPORT}" -eq 1 ]]; then
    if [[ -z "${EXPORT_FILE}" ]]; then
        echo "error: the snapshot has no .surql to import." >&2
        exit 1
    fi
    import_via_compose_network "${EXPORT_FILE}"
    echo "Import complete. Start site-server next, check the manifest counts and the running encryption key, then open the proxy."
else
    echo "Secrets are installed. site-server must stay stopped."
    echo "Next: start only surrealdb on an empty volume using ${SECRETS_DEST}, then:"
    echo "  ./scripts/restore.sh --import ${SNAPSHOT:-latest}"
    echo "After the import, start site-server, check counts and the running key, then open the proxy."
fi

echo
echo "Restore directory: ${RESTORE_DIR}"
echo "Review the restored data, then clean up with: rm -rf ${RESTORE_DIR}"
