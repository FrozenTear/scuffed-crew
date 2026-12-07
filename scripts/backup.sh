#!/usr/bin/env bash
# Scuffed Crew off-host backup.
#
# Snapshot, with restic:
#   - a logical .surql export (HTTP GET /export, not the surreal CLI)
#   - a per-table row-count manifest and the SurrealDB image reference
#   - the surrealdb-data, uploads-data, reports-data, and strfry-data volumes
#   - data/secrets.env (ENCRYPTION_KEY) plus encryption-key.fingerprint
#
# hero-icons-data stays out until FrozenTear says otherwise.
# packs-data stays out. The copy of record is the pack build machine.
#
# SurrealDB 3.2.3 answers "Method not allowed" for `surreal export` and
# `surreal is-ready` over HTTP, and it does not export over a websocket.
# The export and the count queries run inside the site-server container,
# which has curl and the SURREALDB_* variables. The database password is
# written to curl's config on stdin (`-K -`). It is not a process argument.
#
# This script never writes to the live database. It GETs /export and POSTs
# two read-only statements: `INFO FOR DB` and `SELECT count() FROM <table>
# GROUP ALL`.
#
# Repository, password file, backend credentials, and healthchecks URLs
# come from the environment or from /etc/scuffed-crew/backup.env (mode 600,
# root). See deploy/backup.env.example. Any restic backend is fine.
#
# Retention (applied on Sundays, Europe/Oslo, in this same job):
#   14 daily, 8 weekly, 6 monthly. `restic forget --prune` is weekly.
#
# Prerequisites:
#   - restic installed and the repository initialized (scripts/backup-init.sh)
#   - the site-server and SurrealDB containers running
#   - python3 on the host (manifest JSON)
#
# Environment (required, usually from /etc/scuffed-crew/backup.env):
#   RESTIC_REPOSITORY       Off-host URL (sftp:, s3:, b2:, rest:, ...).
#                           A local path is refused unless BACKUP_ALLOW_LOCAL_REPO=1.
#   RESTIC_PASSWORD         Interactive runs
#     or RESTIC_PASSWORD_FILE
#                           Root-owned mode 600 file. Not in the snapshot.
#
# Environment (optional):
#   HEALTHCHECKS_URL            Ping URL for this backup (no trailing slash)
#   SCUFFED_DB_CONTAINER        Default: scuffed-crew-surrealdb-1
#   SCUFFED_SITE_CONTAINER      Default: scuffed-crew_site-server_1
#   SCUFFED_SECRETS_FILE        Override the secrets.env path (tests)
#   SCUFFED_BACKUP_ENV_FILE     Override the backup env file (tests)
#   SCUFFED_BACKUP_WDAY         1-7, Monday-Sunday. Tests only. Unset on the server.
#   COMPOSE_FILE                Honoured if a command here calls compose.
#                               This script does not call compose.

set -euo pipefail
# A parent `bash -x` would print secrets.env assignments. Tracing stays off.
set +x

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT="$(cd "${SCRIPT_DIR}/.." && pwd)"
# shellcheck source=lib/encryption-key.sh
source "${SCRIPT_DIR}/lib/encryption-key.sh"
# shellcheck source=lib/restic-access.sh
source "${SCRIPT_DIR}/lib/restic-access.sh"

umask 077

# Fill variables that are still empty from the root-only env file.
# Caller and systemd EnvironmentFile win. Values are taken literally.
apply_backup_env_file() {
    local file="${SCUFFED_BACKUP_ENV_FILE:-/etc/scuffed-crew/backup.env}"
    local line key val first last
    [[ -f "${file}" ]] || return 0
    while IFS= read -r line || [[ -n "${line}" ]]; do
        line="${line%$'\r'}"
        [[ "${line}" =~ ^[[:space:]]*# ]] && continue
        [[ -z "${line//[[:space:]]/}" ]] && continue
        [[ "${line}" =~ ^[[:space:]]*([A-Za-z_][A-Za-z0-9_]*)=(.*)$ ]] || continue
        key="${BASH_REMATCH[1]}"
        val="${BASH_REMATCH[2]}"
        val="${val#"${val%%[![:space:]]*}"}"
        val="${val%"${val##*[![:space:]]}"}"
        if (( ${#val} >= 2 )); then
            first="${val:0:1}"
            last="${val: -1}"
            if [[ "${first}" == "${last}" && ( "${first}" == '"' || "${first}" == "'" ) ]]; then
                val="${val:1:${#val}-2}"
            fi
        fi
        if [[ -z "${!key:-}" ]]; then
            printf -v "${key}" '%s' "${val}"
            export "${key?}"
        fi
    done < "${file}"
}

apply_backup_env_file

SECRETS_FILE=""
if [[ -n "${SCUFFED_SECRETS_FILE:-}" ]]; then
    if [[ -f "${SCUFFED_SECRETS_FILE}" ]]; then
        SECRETS_FILE="${SCUFFED_SECRETS_FILE}"
    fi
else
    for f in "${ROOT}/data/secrets.env" /opt/scuffed-crew/data/secrets.env /opt/scuffed-crew/.env; do
        if [[ -f "$f" ]]; then
            SECRETS_FILE="$f"
            break
        fi
    done
fi

# data/secrets.env is copied into the snapshot. A restic password stored there
# would ship inside the repository it unlocks.
if [[ -n "${SECRETS_FILE}" ]] && secrets_file_defines_restic_password "${SECRETS_FILE}"; then
    echo "error: RESTIC_PASSWORD must not be set in ${SECRETS_FILE}." >&2
    echo "  That file is included in the restic snapshot. Use RESTIC_PASSWORD_FILE" >&2
    echo "  (root-owned, mode 600, outside the repo) for the timer, and keep a copy" >&2
    echo "  of the password in a password manager." >&2
    exit 1
fi

# The timer exports RESTIC_* before this script runs. Do not let secrets.env
# overwrite an off-host repository or password-file path.
_repo_set=${RESTIC_REPOSITORY+y}
_repo=${RESTIC_REPOSITORY-}
_pw_set=${RESTIC_PASSWORD+y}
_pw=${RESTIC_PASSWORD-}
_pwfile_set=${RESTIC_PASSWORD_FILE+y}
_pwfile=${RESTIC_PASSWORD_FILE-}
_allow_set=${BACKUP_ALLOW_LOCAL_REPO+y}
_allow=${BACKUP_ALLOW_LOCAL_REPO-}
_sftp_set=${SFTP_COMMAND+y}
_sftp=${SFTP_COMMAND-}
if [[ -n "${SECRETS_FILE}" ]]; then
    # shellcheck disable=SC1090
    set -a
    # shellcheck source=/dev/null
    source "${SECRETS_FILE}"
    set +a
fi
[[ -n "${_repo_set}" ]] && RESTIC_REPOSITORY="${_repo}"
[[ -n "${_pw_set}" ]] && RESTIC_PASSWORD="${_pw}"
[[ -n "${_pwfile_set}" ]] && RESTIC_PASSWORD_FILE="${_pwfile}"
[[ -n "${_allow_set}" ]] && BACKUP_ALLOW_LOCAL_REPO="${_allow}"
[[ -n "${_sftp_set}" ]] && SFTP_COMMAND="${_sftp}"
unset _repo_set _repo _pw_set _pw _pwfile_set _pwfile _allow_set _allow _sftp_set _sftp

if ! load_restic_access; then
    exit 1
fi

# Fail before any export. A snapshot without ENCRYPTION_KEY cannot decrypt
# Nostr keys, OAuth ids, or DMs after the host is lost.
if [[ -z "${SECRETS_FILE}" ]] || ! read_encryption_material "${SECRETS_FILE}"; then
    echo "error: ENCRYPTION_KEY is missing or blank (${SECRETS_FILE:-no secrets file found})" >&2
    echo "  Refusing to back up data that cannot be decrypted after restore." >&2
    echo "  data/secrets.env must contain the ENCRYPTION_KEY that sealed the database." >&2
    exit 1
fi

# The checks above read the secrets file. Drop the exported copies so
# podman, restic, and curl do not inherit them. The export reads the
# database password from the site-server environment. stage_secrets reads
# the secrets file again when it builds the snapshot copy.
unset SURREALDB_PASSWORD SURREALDB_ROOT_PASSWORD SURREAL_PASS \
    ENCRYPTION_KEY ENCRYPTION_KEY_PREVIOUS ENCRYPTION_KEY_VERSION \
    EK_KEY EK_VERSION EK_PREVIOUS || true

SURREAL_NS="${SURREALDB_NS:-scuffed_crew}"
SURREAL_DB="${SURREALDB_DB:-main}"
SCUFFED_DB_CONTAINER="${SCUFFED_DB_CONTAINER:-scuffed-crew-surrealdb-1}"
SCUFFED_SITE_CONTAINER="${SCUFFED_SITE_CONTAINER:-scuffed-crew_site-server_1}"
HEALTHCHECKS_URL="${HEALTHCHECKS_URL:-}"

command -v python3 >/dev/null 2>&1 || {
    echo "error: python3 is required on the host to write the row-count manifest." >&2
    exit 1
}
command -v podman >/dev/null 2>&1 || {
    echo "error: podman is required." >&2
    exit 1
}
command -v restic >/dev/null 2>&1 || {
    echo "error: restic is required." >&2
    exit 1
}

# Runs inside the site-server container (/bin/sh, not bash). The database
# password is expanded there from the container environment and passed to
# curl on stdin. It is not an argument of podman or curl.
SITE_HTTP_SH=$(cat <<'EOS'
set -eu
mode=$1
query=${2-}
ns=${SURREALDB_NS:-scuffed_crew}
db=${SURREALDB_DB:-main}
if [ -z "${SURREALDB_USER:-}" ] || [ -z "${SURREALDB_PASSWORD:-}" ]; then
  echo "error: site-server is missing SURREALDB_USER or SURREALDB_PASSWORD" >&2
  exit 1
fi
u=$(printf '%s' "$SURREALDB_USER" | sed 's/\\/\\\\/g; s/"/\\"/g')
p=$(printf '%s' "$SURREALDB_PASSWORD" | sed 's/\\/\\\\/g; s/"/\\"/g')
auth=$(printf 'user = "%s:%s"\n' "$u" "$p")
unset u p
case "$mode" in
  export)
    printf '%s\n' "$auth" | curl -sS -f -K - \
      -H "surreal-ns: $ns" \
      -H "surreal-db: $db" \
      -H "Accept: text/plain" \
      --max-time 600 \
      "http://surrealdb:8000/export"
    ;;
  sql)
    if [ -z "$query" ]; then
      echo "error: missing query" >&2
      exit 1
    fi
    case "$query" in
      "INFO FOR DB;"|SELECT\ count\(\)\ FROM\ *\ GROUP\ ALL\;)
        ;;
      *)
        echo "error: refusing a query that is not INFO FOR DB or a count" >&2
        exit 1
        ;;
    esac
    printf '%s\n' "$auth" | curl -sS -f -K - \
      -H "surreal-ns: $ns" \
      -H "surreal-db: $db" \
      -H "Accept: application/json" \
      -H "Content-Type: text/plain" \
      --data-binary "$query" \
      --max-time 120 \
      "http://surrealdb:8000/sql"
    ;;
  *)
    echo "error: unknown mode ${mode}" >&2
    exit 2
    ;;
esac
EOS
)

run_in_site() {
    podman exec "${SCUFFED_SITE_CONTAINER}" /bin/sh -c "${SITE_HTTP_SH}" scuffed-http "$@"
}

# A Surreal export starts with a comment or a statement and contains
# OPTION IMPORT, a DEFINE, or an INSERT. An HTML or JSON error body does not.
looks_like_surql_export() {
    local first
    first="$(grep -a -m1 -v '^[[:space:]]*$' "$1" 2>/dev/null || true)"
    [[ "${first}" == --* || "${first}" == OPTION* || "${first}" == DEFINE* ]] || return 1
    grep -a -qE '^(OPTION IMPORT|DEFINE |INSERT )' "$1"
}

ping_hc() {
    if [[ -n "${HEALTHCHECKS_URL}" ]]; then
        curl -fsS --retry 3 --max-time 10 "${HEALTHCHECKS_URL}${1:-}" >/dev/null 2>&1 || true
    fi
}

resolve_volume() {
    local suffix="$1"
    local name path
    case "${suffix}" in
        hero-icons-data|packs-data)
            echo "error: ${suffix} is not part of this backup." >&2
            return 1
            ;;
    esac
    for name in "${suffix}" "scuffed-crew_${suffix}" "${COMPOSE_PROJECT_NAME:-}_${suffix}"; do
        [[ -z "${name#_}" || "${name}" == "_"* ]] && continue
        path="$(podman volume inspect "${name}" --format '{{.Mountpoint}}' 2>/dev/null || true)"
        if [[ -n "${path}" && -d "${path}" ]]; then
            echo "${path}"
            return 0
        fi
    done
    while IFS= read -r name; do
        [[ -z "${name}" ]] && continue
        case "${name}" in
            *hero-icons-data|*packs-data) continue ;;
        esac
        path="$(podman volume inspect "${name}" --format '{{.Mountpoint}}' 2>/dev/null || true)"
        if [[ -n "${path}" && -d "${path}" ]]; then
            echo "${path}"
            return 0
        fi
    done < <(podman volume ls --format '{{.Name}}' 2>/dev/null | grep -E "${suffix}$" || true)
    return 1
}

backup_weekday() {
    if [[ -n "${SCUFFED_BACKUP_WDAY:-}" ]]; then
        printf '%s\n' "${SCUFFED_BACKUP_WDAY}"
    else
        TZ=Europe/Oslo date +%u
    fi
}

EXPORT_DIR=""
SECRETS_STAGE=""
hc_failed=0
cleanup() {
    [[ -n "${EXPORT_DIR}" ]] && rm -rf "${EXPORT_DIR}"
    [[ -n "${SECRETS_STAGE}" ]] && rm -rf "${SECRETS_STAGE}"
    if [[ "${hc_failed}" == 1 ]]; then
        ping_hc /fail
    fi
}

EXPORT_DIR="$(mktemp -d)"
SECRETS_STAGE="$(mktemp -d)"
chmod 700 "${EXPORT_DIR}" "${SECRETS_STAGE}"
hc_failed=1
trap cleanup EXIT

ping_hc "/start"
echo "$(date -Iseconds) Starting backup..."
echo "Leaving hero-icons-data out of this snapshot (needs a separate yes from FrozenTear)."
echo "Leaving packs-data out of this snapshot (the copy of record is the pack build)."

# 1. Logical export via HTTP inside the site-server container.
#    Write to a temp file and rename only after the body is non-empty.
EXPORT_FILE="${EXPORT_DIR}/${SURREAL_NS}_${SURREAL_DB}.surql"
EXPORT_TMP="${EXPORT_DIR}/.export.partial"
echo "Exporting ${SURREAL_NS}/${SURREAL_DB} via HTTP /export in ${SCUFFED_SITE_CONTAINER}..."
if ! run_in_site export > "${EXPORT_TMP}"; then
    rm -f "${EXPORT_TMP}"
    echo "error: database export request failed (curl /export in ${SCUFFED_SITE_CONTAINER})." >&2
    exit 1
fi
if [[ ! -s "${EXPORT_TMP}" ]]; then
    rm -f "${EXPORT_TMP}"
    echo "error: database export is empty (0 bytes)." >&2
    exit 1
fi
if ! looks_like_surql_export "${EXPORT_TMP}"; then
    rm -f "${EXPORT_TMP}"
    echo "error: database export is not a SurrealQL export." >&2
    exit 1
fi
mv "${EXPORT_TMP}" "${EXPORT_FILE}"
chmod 600 "${EXPORT_FILE}"
echo "Export saved ($(wc -c < "${EXPORT_FILE}" | tr -d '[:space:]') bytes)."

# 2. Read-only row counts and the running SurrealDB image.
echo "Writing row-count manifest..."
IMAGE_REF="$(podman inspect "${SCUFFED_DB_CONTAINER}" --format '{{.ImageName}}' 2>/dev/null || true)"
if [[ -z "${IMAGE_REF}" || "${IMAGE_REF}" == "<no value>" ]]; then
    IMAGE_REF="$(podman inspect "${SCUFFED_DB_CONTAINER}" --format '{{.Config.Image}}' 2>/dev/null || true)"
fi
if [[ -z "${IMAGE_REF}" || "${IMAGE_REF}" == "<no value>" ]]; then
    echo "error: could not read the image of ${SCUFFED_DB_CONTAINER}." >&2
    exit 1
fi

INFO_TMP="${EXPORT_DIR}/.info.json"
if ! run_in_site sql "INFO FOR DB;" > "${INFO_TMP}"; then
    rm -f "${INFO_TMP}"
    echo "error: INFO FOR DB failed." >&2
    exit 1
fi

TABLES_TMP="${EXPORT_DIR}/.tables"
python3 - "${INFO_TMP}" > "${TABLES_TMP}" <<'PY'
import json, sys
path = sys.argv[1]
with open(path, "r", encoding="utf-8") as fh:
    data = json.load(fh)
if isinstance(data, list):
    if not data or not isinstance(data[0], dict):
        sys.exit("INFO FOR DB returned an empty response")
    item = data[0]
    status = item.get("status", "OK")
    if status != "OK":
        sys.exit("INFO FOR DB status " + str(status))
    data = item.get("result")
if not isinstance(data, dict) or not isinstance(data.get("tables"), dict):
    sys.exit("INFO FOR DB did not return a tables object")
for name in data["tables"]:
    print(name)
PY

COUNTS_TMP="${EXPORT_DIR}/.counts"
: > "${COUNTS_TMP}"
while IFS= read -r table || [[ -n "${table}" ]]; do
    [[ -z "${table}" ]] && continue
    if [[ ! "${table}" =~ ^[A-Za-z_][A-Za-z0-9_]*$ ]]; then
        echo "error: refusing unexpected table name from INFO FOR DB." >&2
        exit 1
    fi
    count_query="SELECT count() FROM ${table} GROUP ALL;"
    COUNT_JSON="${EXPORT_DIR}/.count.json"
    if ! run_in_site sql "${count_query}" > "${COUNT_JSON}"; then
        echo "error: count query failed for ${table}." >&2
        exit 1
    fi
    count_value="$(python3 - "${COUNT_JSON}" <<'PY'
import json, sys
with open(sys.argv[1], "r", encoding="utf-8") as fh:
    data = json.load(fh)
if isinstance(data, list):
    if not data or not isinstance(data[0], dict):
        sys.exit("empty count response")
    item = data[0]
    if item.get("status", "OK") != "OK":
        sys.exit("count status " + str(item.get("status")))
    data = item.get("result")
if isinstance(data, list):
    if len(data) != 1 or not isinstance(data[0], dict):
        sys.exit("expected one count row")
    data = data[0]
if not isinstance(data, dict) or "count" not in data:
    sys.exit("count field missing")
n = data["count"]
if isinstance(n, bool):
    sys.exit("count is not an integer")
if isinstance(n, float):
    if not n.is_integer():
        sys.exit("count is not an integer")
    n = int(n)
if not isinstance(n, int) or n < 0:
    sys.exit("count is not an integer")
print(n)
PY
)"
    printf '%s\t%s\n' "${table}" "${count_value}" >> "${COUNTS_TMP}"
    rm -f "${COUNT_JSON}"
done < "${TABLES_TMP}"

MANIFEST="${EXPORT_DIR}/manifest.json"
GENERATED_AT="$(date -Iseconds)"
python3 - "${IMAGE_REF}" "${SURREAL_NS}" "${SURREAL_DB}" "${GENERATED_AT}" "${COUNTS_TMP}" "${MANIFEST}" <<'PY'
import json, sys
image, ns, db, generated, counts_path, dest = sys.argv[1:]
tag = ""
ref = image.split("@", 1)[0]
leaf = ref.rsplit("/", 1)[-1]
if ":" in leaf:
    tag = leaf.rsplit(":", 1)[-1]
tables = {}
with open(counts_path, "r", encoding="utf-8") as fh:
    for line in fh:
        line = line.rstrip("\n")
        if not line:
            continue
        name, raw = line.split("\t", 1)
        tables[name] = int(raw)
doc = {
    "surrealdb_image": image,
    "surrealdb_image_tag": tag,
    "namespace": ns,
    "database": db,
    "generated_at": generated,
    "tables": tables,
}
with open(dest, "w", encoding="utf-8") as fh:
    json.dump(doc, fh, indent=2, sort_keys=True)
    fh.write("\n")
PY
chmod 600 "${MANIFEST}"
rm -f "${INFO_TMP}" "${TABLES_TMP}" "${COUNTS_TMP}"
echo "Manifest written ($(wc -l < "${MANIFEST}" | tr -d '[:space:]') lines, image ${IMAGE_REF})."

# 3. Volume mount paths. hero-icons-data and packs-data are not in this list.
BACKUP_PATHS=("${EXPORT_DIR}")
if VOLUME_PATH="$(resolve_volume surrealdb-data)"; then
    BACKUP_PATHS+=("${VOLUME_PATH}")
    echo "Including Surreal volume data from ${VOLUME_PATH}"
fi
if UPLOADS_PATH="$(resolve_volume uploads-data)"; then
    BACKUP_PATHS+=("${UPLOADS_PATH}")
    echo "Including uploads volume from ${UPLOADS_PATH}"
fi
if REPORTS_PATH="$(resolve_volume reports-data)"; then
    BACKUP_PATHS+=("${REPORTS_PATH}")
    echo "Including reports volume from ${REPORTS_PATH}"
fi
if STRFRY_PATH="$(resolve_volume strfry-data)"; then
    BACKUP_PATHS+=("${STRFRY_PATH}")
    echo "Including strfry volume from ${STRFRY_PATH}"
fi

echo "Including secrets.env (encryption key) in the restic snapshot"
stage_secrets_for_backup "${SECRETS_STAGE}" "${SECRETS_FILE}"
unset EK_KEY EK_VERSION EK_PREVIOUS || true
BACKUP_PATHS+=("${SECRETS_STAGE}")

for _backup_path in "${BACKUP_PATHS[@]}"; do
    restic_password_file_not_inside "${_backup_path}"
done
unset _backup_path

# 4. Restic backup. Backend credentials are whatever the env file exported
#    (AWS_*, B2_*, RESTIC_REST_*, ...). This script does not pick a backend.
echo "Running restic backup..."
restic_invoke backup \
    --tag scuffed-crew \
    --tag surrealdb \
    --tag secrets \
    "${BACKUP_PATHS[@]}"

# 5. Weekly prune. Other days keep every snapshot so a missed Sunday is the
#    only way retention lags, and a weekday run cannot delete history.
if [[ "$(backup_weekday)" == "7" ]]; then
    echo "Sunday in Europe/Oslo: restic forget --prune (14 daily, 8 weekly, 6 monthly)."
    restic_invoke forget \
        --prune \
        --tag scuffed-crew \
        --keep-daily 14 \
        --keep-weekly 8 \
        --keep-monthly 6
else
    echo "Skipping restic forget --prune until Sunday (Europe/Oslo)."
fi

echo "$(date -Iseconds) Backup complete."
hc_failed=0
ping_hc
