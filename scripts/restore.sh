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
#   ./scripts/restore.sh --import-file path/to/export.surql
#   ./scripts/restore.sh --copy-volumes
#
# Without --import-file this restores the snapshot into one directory
# (<repo>/data/restore, or SCUFFED_RESTORE_DIR), installs secrets when
# asked or when SCUFFED_RESTORE_INSTALL_SECRETS=1, and checks
# ENCRYPTION_KEY. It does not import and it does not start a container.
# --import-file posts one .surql that is already on disk to the surrealdb
# container. It refuses a database that already has tables, defines the
# namespace and database, accepts an import only when every statement
# status is exactly OK, and compares every table in the target with
# manifest.json before it reports success. The manifest must sit beside
# the export. --copy-volumes copies scuffed-crew_uploads-data,
# scuffed-crew_reports-data, and scuffed-crew_strfry-data (if present)
# from the restore directory onto those volumes.
# The password is read from the secrets file and passed to curl on stdin.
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

# mktemp dirs created during import. An EXIT trap still runs when set -e
# ends the shell, which a RETURN trap inside the function does not.
IMPORT_SCRATCH=""
cleanup_import_scratch() {
    if [[ -n "${IMPORT_SCRATCH}" ]]; then
        rm -rf "${IMPORT_SCRATCH}"
    fi
}
trap cleanup_import_scratch EXIT
# A parent `bash -x` would print secret assignments. Tracing stays off.
set +x

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT="$(cd "${SCRIPT_DIR}/.." && pwd)"
# shellcheck source=lib/encryption-key.sh
source "${SCRIPT_DIR}/lib/encryption-key.sh"
# shellcheck source=lib/restic-access.sh
source "${SCRIPT_DIR}/lib/restic-access.sh"

SECRETS_DEST="${SCUFFED_SECRETS_FILE:-${ROOT}/data/secrets.env}"
DO_IMPORT=0
DO_VOLUMES=0
IMPORT_FILE=""
SNAPSHOT=""
while [[ $# -gt 0 ]]; do
    case "$1" in
        --copy-volumes)
            DO_VOLUMES=1
            shift
            ;;
        --import-file)
            DO_IMPORT=1
            IMPORT_FILE="${2:-}"
            if [[ -z "${IMPORT_FILE}" ]]; then
                echo "error: --import-file needs the path of a .surql file." >&2
                exit 1
            fi
            shift 2
            ;;
        --help|-h)
            echo "usage: restore.sh [snapshot-id]"
            echo "       restore.sh --import-file path/to/export.surql"
            echo "       restore.sh --copy-volumes"
            exit 0
            ;;
        --*)
            echo "error: unknown option: $1" >&2
            exit 2
            ;;
        *)
            SNAPSHOT="$1"
            shift
            ;;
    esac
done

if [[ -n "${IMPORT_FILE}" ]]; then
    if [[ ! -f "${IMPORT_FILE}" ]]; then
        echo "error: --import-file ${IMPORT_FILE} was not found." >&2
        exit 1
    fi
    RESTORE_DIR="$(cd "$(dirname "${IMPORT_FILE}")" && pwd)"
    EXPORT_FILE="$(cd "$(dirname "${IMPORT_FILE}")" && pwd)/$(basename "${IMPORT_FILE}")"
elif [[ "${DO_VOLUMES}" -eq 1 && "${DO_IMPORT}" -eq 0 ]]; then
    RESTORE_DIR="${SCUFFED_RESTORE_DIR:-${ROOT}/data/restore}"
else
# Reads /etc/scuffed-crew/backup.env when RESTIC_* and SFTP_COMMAND are unset.
apply_backup_env_file
load_restic_access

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

# One directory, reused on every run. The volume trees, the .surql, and
# manifest.json all land here. Do not leave that tree under /tmp.
RESTORE_DIR="${SCUFFED_RESTORE_DIR:-${ROOT}/data/restore}"
if [[ "${RESTORE_DIR}" == "/" || "${RESTORE_DIR}" == "${ROOT}" || "${RESTORE_DIR}" == "${HOME:-}" ]]; then
    echo "error: refusing to clear ${RESTORE_DIR}." >&2
    exit 1
fi
rm -rf "${RESTORE_DIR}"
mkdir -p "${RESTORE_DIR}"
chmod 700 "${RESTORE_DIR}"
echo "Restoring snapshot '${SNAPSHOT}' to ${RESTORE_DIR}..."
echo "Reuse this snapshot. Do not run restore.sh again with latest."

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
echo "Do not start site-server until the import has finished."
echo "First boot seeds rows such as bootstrap_lock:setup, and the export's INSERT then fails on those ids."
fi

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

# podman on the server. The drill may set SCUFFED_CONTAINER_CLI="sudo docker".
container_cli() {
    if [[ -n "${SCUFFED_CONTAINER_CLI:-}" ]]; then
        # shellcheck disable=SC2086
        ${SCUFFED_CONTAINER_CLI} "$@"
    else
        podman "$@"
    fi
}

# Running site-server, under either compose name (hyphen or underscore) or
# the compose service label. A stopped container does not block the import.
site_server_is_running() {
    local name label ids rc
    for label in com.docker.compose.service io.podman.compose.service; do
        rc=0
        ids="$(container_cli ps -q --filter "label=${label}=site-server")" || rc=$?
        if [[ "${rc}" -ne 0 ]]; then
            echo "error: could not list containers (ps exited ${rc}). Refusing to import." >&2
            return 2
        fi
        if [[ -n "${ids}" ]]; then
            return 0
        fi
    done
    rc=0
    ids="$(container_cli ps --format '{{.Names}}')" || rc=$?
    if [[ "${rc}" -ne 0 ]]; then
        echo "error: could not list containers (ps exited ${rc}). Refusing to import." >&2
        return 2
    fi
    while IFS= read -r name; do
        [[ -n "${name}" ]] || continue
        case "${name}" in
            site-server|*-site-server|*-site-server-*|*_site-server|*_site-server_*)
                return 0
                ;;
        esac
    done <<< "${ids}"
    if [[ -n "${SCUFFED_SITE_CONTAINER:-}" ]]; then
        rc=0
        name="$(container_cli inspect -f '{{.State.Running}}' "${SCUFFED_SITE_CONTAINER}" 2>/dev/null)" || rc=$?
        if [[ "${rc}" -eq 0 && "${name}" == "true" ]]; then
            return 0
        fi
    fi
    return 1
}

strfry_is_running() {
    local name label ids rc
    for label in com.docker.compose.service io.podman.compose.service; do
        rc=0
        ids="$(container_cli ps -q --filter "label=${label}=strfry")" || rc=$?
        if [[ "${rc}" -ne 0 ]]; then
            echo "error: could not list containers (ps exited ${rc}). Refusing to copy volumes." >&2
            return 2
        fi
        if [[ -n "${ids}" ]]; then
            return 0
        fi
    done
    rc=0
    ids="$(container_cli ps --format '{{.Names}}')" || rc=$?
    if [[ "${rc}" -ne 0 ]]; then
        echo "error: could not list containers (ps exited ${rc}). Refusing to copy volumes." >&2
        return 2
    fi
    while IFS= read -r name; do
        [[ -n "${name}" ]] || continue
        case "${name}" in
            strfry|*-strfry|*-strfry-*|*_strfry|*_strfry_*)
                return 0
                ;;
        esac
    done <<< "${ids}"
    return 1
}

resolve_db_container() {
    local name label id rc found
    if [[ -n "${SCUFFED_DB_CONTAINER:-}" ]]; then
        printf '%s\n' "${SCUFFED_DB_CONTAINER}"
        return 0
    fi
    found=""
    for label in com.docker.compose.service io.podman.compose.service; do
        rc=0
        id="$(container_cli ps -q --filter "label=${label}=surrealdb")" || rc=$?
        if [[ "${rc}" -ne 0 ]]; then
            echo "error: could not list surrealdb containers (ps exited ${rc})." >&2
            return 1
        fi
        if [[ "$(printf '%s\n' "${id}" | grep -c . || true)" -gt 1 ]]; then
            echo "error: more than one surrealdb container is running. Stop the extra one." >&2
            return 1
        fi
        if [[ -n "${id}" ]]; then
            name="$(container_cli inspect -f '{{.Name}}' "${id}")" || return 1
            name="${name#/}"
            if [[ -n "${found}" && "${found}" != "${name}" ]]; then
                echo "error: more than one surrealdb container is running (${found} and ${name})." >&2
                return 1
            fi
            found="${name}"
        fi
    done
    if [[ -n "${found}" ]]; then
        printf '%s\n' "${found}"
        return 0
    fi
    rc=0
    id="$(container_cli ps --format '{{.Names}}')" || rc=$?
    if [[ "${rc}" -ne 0 ]]; then
        echo "error: could not list containers (ps exited ${rc})." >&2
        return 1
    fi
    found=""
    while IFS= read -r name; do
        case "${name}" in
            *-surrealdb|*-surrealdb-*|*_surrealdb|*_surrealdb_*)
                if [[ -n "${found}" ]]; then
                    echo "error: more than one surrealdb container is running (${found} and ${name})." >&2
                    return 1
                fi
                found="${name}"
                ;;
        esac
    done <<< "${id}"
    if [[ -n "${found}" ]]; then
        printf '%s\n' "${found}"
        return 0
    fi
    printf '%s\n' "scuffed-crew-surrealdb-1"
}

# Copy scuffed-crew_<name>/_data from the snapshot onto that volume.
# uploads-data and reports-data are required. strfry-data is optional.
copy_snapshot_volumes() {
    local restore_dir="$1"
    local suffix vol src dest candidate
    if [[ ! -d "${restore_dir}" ]]; then
        echo "error: restore directory ${restore_dir} does not exist." >&2
        return 1
    fi
    local guard_rc=0
    site_server_is_running || guard_rc=$?
    if [[ "${guard_rc}" -eq 0 ]]; then
        echo "error: site-server is running. Stop it before copying volumes." >&2
        return 1
    fi
    if [[ "${guard_rc}" -eq 2 ]]; then
        return 1
    fi
    guard_rc=0
    strfry_is_running || guard_rc=$?
    if [[ "${guard_rc}" -eq 0 ]]; then
        echo "error: strfry is running. Stop it before copying volumes." >&2
        return 1
    fi
    if [[ "${guard_rc}" -eq 2 ]]; then
        return 1
    fi
    for suffix in uploads-data reports-data strfry-data; do
        vol="${SCUFFED_RESTORE_VOLUME_PREFIX:-scuffed-crew_}${suffix}"
        src=""
        while IFS= read -r candidate; do
            src="${candidate}"
            break
        done < <(find "${restore_dir}" -type d -path "*/${vol}/_data")
        if [[ -z "${src}" ]]; then
            if [[ "${suffix}" == "strfry-data" ]]; then
                echo "no ${vol} in this snapshot"
                continue
            fi
            echo "error: required volume ${vol} is not in the snapshot." >&2
            return 1
        fi
        if ! container_cli volume inspect "${vol}" >/dev/null 2>&1; then
            container_cli volume create "${vol}" >/dev/null
        fi
        dest="$(container_cli volume inspect "${vol}" --format '{{.Mountpoint}}')"
        if [[ -z "${dest}" ]]; then
            echo "error: ${vol} has no mountpoint." >&2
            return 1
        fi
        case "${dest}" in
            *"/${vol}/"*|*"/${vol}") ;;
            *)
                echo "error: ${dest} is not ${vol}." >&2
                return 1
                ;;
        esac
        if [[ -d "${dest}" ]]; then
            find "${dest}" -mindepth 1 -delete
            cp -a "${src}/." "${dest}/"
        elif command -v sudo >/dev/null 2>&1 && sudo test -d "${dest}"; then
            sudo find "${dest}" -mindepth 1 -delete
            sudo cp -a "${src}/." "${dest}/"
        else
            echo "error: ${vol} has no mountpoint." >&2
            return 1
        fi
        echo "restored ${vol} from ${src}"
    done
}

# Import only while site-server is stopped, into the surrealdb container on
# the compose network. The root password comes from the installed secrets
# file and is passed to curl on stdin, never as an argument.
import_via_compose_network() {
    local file="$1"
    local manifest="${SCUFFED_MANIFEST:-$(dirname "${file}")/manifest.json}"
    local db_name ip user pass u p body http row table expected got scratch guard_rc
    scratch="$(mktemp -d)"
    IMPORT_SCRATCH="${scratch}"
    local guard_rc=0
    site_server_is_running || guard_rc=$?
    if [[ "${guard_rc}" -eq 0 ]]; then
        echo "error: site-server is running. Stop it before the import." >&2
        echo "  This matches a compose service label of site-server and both container names (hyphen and underscore)." >&2
        echo "  Leave surrealdb running. Do not import through site-server." >&2
        return 1
    fi
    if [[ "${guard_rc}" -eq 2 ]]; then
        return 1
    fi
    db_name="$(resolve_db_container)" || return 1
    ip="$(container_cli inspect -f '{{range .NetworkSettings.Networks}}{{.IPAddress}} {{end}}' "${db_name}" 2>/dev/null | awk '{print $1}')" || true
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
    if [[ ! "${SURREAL_NS}" =~ ^[A-Za-z_][A-Za-z0-9_]*$ || ! "${SURREAL_DB}" =~ ^[A-Za-z_][A-Za-z0-9_]*$ ]]; then
        echo "error: namespace or database is not an identifier." >&2
        return 1
    fi
    if [[ ! -f "${manifest}" ]]; then
        echo "error: ${manifest} is missing. The manifest must sit beside the export." >&2
        return 1
    fi
    if ! python3 -B - "${manifest}" "${file}" "${SURREAL_NS}" "${SURREAL_DB}" > "${scratch}/tables" <<'PY'
import hashlib, json, sys
doc = json.load(open(sys.argv[1], encoding="utf-8"))
export_path, want_ns, want_db = sys.argv[2], sys.argv[3], sys.argv[4]
if not isinstance(doc, dict) or "tables" not in doc or not isinstance(doc.get("tables"), dict):
    sys.exit("manifest has no tables object")
ns, db = doc.get("namespace"), doc.get("database")
if ns != want_ns or db != want_db:
    sys.exit("manifest namespace/database is %s/%s, secrets say %s/%s" % (ns, db, want_ns, want_db))
if "export_sha256" in doc:
    digest = hashlib.sha256(open(export_path, "rb").read()).hexdigest()
    if digest != doc["export_sha256"]:
        sys.exit("export sha256 does not match the manifest")
tables = doc["tables"]
if not tables:
    sys.exit("manifest has no tables")
for name, count in tables.items():
    if not name or not all(ch.isalnum() or ch == "_" for ch in name) or name[0].isdigit():
        sys.exit("manifest table name is not an identifier: " + str(name))
    if isinstance(count, bool) or not isinstance(count, int) or count < 0:
        sys.exit("manifest count is not an integer: " + str(name))
for name, count in sorted(tables.items()):
    print(f"{name} {count}")
PY
    then
        echo "error: manifest was not accepted." >&2
        return 1
    fi
    if [[ ! -s "${scratch}/tables" ]]; then
        echo "error: manifest was not accepted." >&2
        return 1
    fi
    command -v python3 >/dev/null 2>&1 || {
        echo "error: python3 is required to check the import." >&2
        return 1
    }
    u="$(printf '%s' "${user}" | sed 's/\\/\\\\/g; s/"/\\"/g')"
    p="$(printf '%s' "${pass}" | sed 's/\\/\\\\/g; s/"/\\"/g')"
    unset pass
    body="${scratch}/body"
    echo "Defining ${SURREAL_NS}/${SURREAL_DB} on ${db_name} at ${ip}:8000. site-server is stopped."
    http="$(printf 'user = "%s:%s"\n' "${u}" "${p}" | curl -sS -K - \
        -o "${body}" -w '%{http_code}' \
        -H "surreal-ns: ${SURREAL_NS}" \
        -H "surreal-db: ${SURREAL_DB}" \
        -H "Accept: application/json" \
        -H "Content-Type: text/plain" \
        --data-binary "DEFINE NAMESPACE IF NOT EXISTS ${SURREAL_NS}; DEFINE DATABASE IF NOT EXISTS ${SURREAL_DB};" \
        --max-time 60 \
        "http://${ip}:8000/sql")" || { rm -f "${body}"; unset u p; return 1; }
    if [[ "${http}" != 2* ]] || ! python3 - "${body}" <<'PY'
import json, sys
body = json.load(open(sys.argv[1], encoding="utf-8"))
if not isinstance(body, list):
    sys.exit("DEFINE response was not a statement list")
for item in body:
    if not isinstance(item, dict) or item.get("status") != "OK":
        sys.exit("DEFINE failed: " + str(item.get("result") if isinstance(item, dict) else item))
PY
    then
        echo "error: could not define ${SURREAL_NS}/${SURREAL_DB} (HTTP ${http})." >&2
        cat "${body}" >&2
        rm -f "${body}"
        unset u p
        return 1
    fi
    http="$(printf 'user = "%s:%s"\n' "${u}" "${p}" | curl -sS -K - \
        -o "${body}" -w '%{http_code}' \
        -H "surreal-ns: ${SURREAL_NS}" \
        -H "surreal-db: ${SURREAL_DB}" \
        -H "Accept: application/json" \
        -H "Content-Type: text/plain" \
        --data-binary "INFO FOR DB;" \
        --max-time 60 \
        "http://${ip}:8000/sql")" || { rm -f "${body}"; unset u p; return 1; }
    if [[ "${http}" != 2* ]] || ! python3 - "${body}" <<'PY'
import json, sys
body = json.load(open(sys.argv[1], encoding="utf-8"))
item = body[0] if isinstance(body, list) and body else {}
if not isinstance(item, dict) or item.get("status") != "OK":
    sys.exit("INFO FOR DB failed")
tables = item.get("result", {}).get("tables") if isinstance(item.get("result"), dict) else None
if tables:
    sys.exit("not empty: " + ", ".join(sorted(tables)))
PY
    then
        echo "error: refusing to import. The target database is not empty, or INFO FOR DB failed (HTTP ${http})." >&2
        cat "${body}" >&2
        rm -f "${body}"
        unset u p
        return 1
    fi
    echo "Importing ${file} into empty ${SURREAL_NS}/${SURREAL_DB}."
    http="$(printf 'user = "%s:%s"\n' "${u}" "${p}" | curl -sS -K - \
        -o "${body}" -w '%{http_code}' \
        -H "surreal-ns: ${SURREAL_NS}" \
        -H "surreal-db: ${SURREAL_DB}" \
        -H "Accept: application/json" \
        -H "Content-Type: application/octet-stream" \
        --data-binary @"${file}" \
        --max-time 600 \
        "http://${ip}:8000/import")" || { rm -f "${body}"; unset u p; return 1; }
    if [[ "${http}" != 2* ]] || ! python3 -B - "${body}" <<'PY'
import json, sys
raw = open(sys.argv[1], encoding="utf-8").read()
try:
    body = json.loads(raw)
except json.JSONDecodeError as exc:
    sys.exit("import response was not JSON: " + str(exc))
if isinstance(body, dict) or not isinstance(body, list):
    sys.exit("import response was not a list of statements")
for item in body:
    if not isinstance(item, dict) or item.get("status") != "OK":
        detail = item.get("result") if isinstance(item, dict) else item
        sys.exit("import statement failed: " + str(detail))
PY
    then
        echo "error: import failed (HTTP ${http}). A 2xx response is not success when a statement returns ERR." >&2
        cat "${body}" >&2
        rm -f "${body}"
        unset u p
        return 1
    fi
    mapfile -t count_rows < "${scratch}/tables"
    for row in "${count_rows[@]}"; do
        table="${row%% *}"
        expected="${row##* }"
        [[ -n "${table}" ]] || continue
        http="$(printf 'user = "%s:%s"\n' "${u}" "${p}" | curl -sS -K - \
            -o "${body}" -w '%{http_code}' \
            -H "surreal-ns: ${SURREAL_NS}" \
            -H "surreal-db: ${SURREAL_DB}" \
            -H "Accept: application/json" \
            -H "Content-Type: text/plain" \
            --data-binary "SELECT count() FROM ${table} GROUP ALL;" \
            --max-time 60 \
            "http://${ip}:8000/sql")" || { rm -f "${body}"; unset u p; return 1; }
        got="$(python3 -B - "${body}" <<'PY'
import json, sys
body = json.load(open(sys.argv[1], encoding="utf-8"))
item = body[0] if isinstance(body, list) and body else {}
if not isinstance(item, dict) or item.get("status") != "OK":
    sys.exit("count query failed: " + str(item.get("result") if isinstance(item, dict) else item))
result = item.get("result")
if isinstance(result, str) or not result:
    sys.exit("count query failed: " + str(result))
print(int(result[0]["count"]))
PY
)" || {
            echo "error: count query for ${table} failed (HTTP ${http})." >&2
            cat "${body}" >&2
            rm -f "${body}"
            unset u p
            return 1
        }
        if [[ "${got}" != "${expected}" ]]; then
            echo "error: ${table} count is ${got}, manifest says ${expected}." >&2
            rm -f "${body}"
            unset u p
            return 1
        fi
        echo "${table}: manifest ${expected}, restored ${got}"
    done
    http="$(printf 'user = "%s:%s"\n' "${u}" "${p}" | curl -sS -K - \
        -o "${body}" -w '%{http_code}' \
        -H "surreal-ns: ${SURREAL_NS}" \
        -H "surreal-db: ${SURREAL_DB}" \
        -H "Accept: application/json" \
        -H "Content-Type: text/plain" \
        --data-binary "INFO FOR DB;" \
        --max-time 60 \
        "http://${ip}:8000/sql")" || { unset u p; return 1; }
    if ! python3 -B - "${body}" "${scratch}/tables" <<'PY'
import json, sys
body = json.load(open(sys.argv[1], encoding="utf-8"))
item = body[0] if isinstance(body, list) and body else {}
if not isinstance(item, dict) or item.get("status") != "OK":
    sys.exit("INFO FOR DB failed after import")
tables = item.get("result", {}).get("tables") if isinstance(item.get("result"), dict) else None
if not isinstance(tables, dict):
    sys.exit("INFO FOR DB did not return a tables object")
expected = set()
for line in open(sys.argv[2], encoding="utf-8"):
    line = line.strip()
    if line:
        expected.add(line.split()[0])
extra = sorted(set(tables) - expected)
if extra:
    sys.exit("target has tables the manifest does not list: " + ", ".join(extra))
PY
    then
        echo "error: the target tables do not match the manifest." >&2
        unset u p
        return 1
    fi
    unset u p
}

if [[ -z "${IMPORT_FILE}" ]]; then
    EXPORT_FILE=$(find "${RESTORE_DIR}" -name '*.surql' -type f | head -1 || true)
fi
if [[ -n "${EXPORT_FILE:-}" ]]; then
    echo "Found logical export: ${EXPORT_FILE}"
fi
if [[ "${DO_VOLUMES}" -eq 1 ]]; then
    copy_snapshot_volumes "${RESTORE_DIR}"
fi
if [[ "${DO_IMPORT}" -eq 1 ]]; then
    if [[ -z "${EXPORT_FILE:-}" ]]; then
        echo "error: the snapshot has no .surql to import." >&2
        exit 1
    fi
    import_via_compose_network "${EXPORT_FILE}"
    echo "Import complete. Counts match the manifest. site-server is still stopped."
    echo "Copy volumes with ./scripts/restore.sh --copy-volumes before starting site-server or strfry."
    echo "Then check the running encryption key, and only then open the proxy."
elif [[ "${DO_VOLUMES}" -eq 0 ]]; then
    echo "Secrets are installed. site-server must stay stopped."
    echo "Next: clear the surrealdb volume and start only surrealdb with ${SECRETS_DEST}, then:"
    echo "  ./scripts/restore.sh --import-file <the .surql path printed above>"
    echo "That command refuses a database that already has tables. It does not start site-server."
fi

echo
echo "Restore directory: ${RESTORE_DIR}"
echo "uploads-data, reports-data and strfry-data, when the snapshot has them, are in this directory."
echo "Copy them onto the stopped volumes before starting site-server or strfry."
