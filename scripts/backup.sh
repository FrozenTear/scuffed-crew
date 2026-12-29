#!/usr/bin/env bash
# Scuffed Crew off-host backup.
#
# Snapshot, with restic:
#   - a logical .surql export (HTTP GET /export, not the surreal CLI)
#   - a per-table row-count manifest and the SurrealDB image reference
#   - the surrealdb-data, uploads-data, reports-data, and strfry-data volumes
#   - data/secrets.env (ENCRYPTION_KEY) plus encryption-key.fingerprint
#
# hero-icons-data stays out under the privacy rule. packs-data stays out.
# The copy of record for packs is the pack build machine.
#
# SurrealDB 3.2.3 answers "Method not allowed" for `surreal export` and
# `surreal is-ready` over HTTP, and it does not export over a websocket.
# The export runs inside the site-server container, which has curl and the
# SURREALDB_* variables. The database password is written to curl's config
# on stdin (`-K -`). It is not a process argument. Row counts are counted
# by importing that export into a throwaway on the image of the running
# SurrealDB container (the same reference the manifest records), not from
# a second query against the live database.
#
# This script never writes to the live database. It only GETs /export.
#
# This script reads /etc/scuffed-crew/backup.env (mode 600) when the
# variables are not already in the environment. systemd's EnvironmentFile
# strips quotes. Any restic backend is fine.
#   SFTP_COMMAND            Optional. When set, every restic call gets
#                           -o sftp.command=<that value> as one argument.
#                           Leave it unset for s3, b2, and rest.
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
# Environment (optional, monitoring):
#   HEALTHCHECKS_URL            Ping URL for this backup (no trailing slash).
#                               Unset or empty skips every ping.
#
# Environment (optional):
#   SCUFFED_DB_CONTAINER        Default: scuffed-crew-surrealdb-1
#   SCUFFED_SITE_CONTAINER      Default: scuffed-crew_site-server_1
#   SCUFFED_SECRETS_FILE        Override the secrets.env path (tests)
#   SCUFFED_BACKUP_ENV_FILE     Override the backup env file (tests)
#   SCUFFED_BACKUP_STAGE        Fixed staging directory. Default:
#                               /var/lib/scuffed-crew/backup-stage
#   SCUFFED_BACKUP_WDAY         1-7, Monday-Sunday. Tests only. Unset on the server.
#   SCUFFED_THROWAWAY_MEMORY    Podman memory cap for the count container.
#                               Default 2g. --memory-swap is set equal to it
#                               (no swap). See docs/deploy.md.
#   COMPOSE_FILE                Honoured if a command here calls compose.
#                               This script does not call compose.

# Drop the previous success marker before anything else. A failure while
# sourcing the libraries, or while creating the lock directory, must not
# leave last night's marker, or the fail unit pings the restore check.
rm -f "${SCUFFED_BACKUP_OK:-/run/scuffed-crew/backup.ok}"

set -euo pipefail
# A parent `bash -x` would print secrets.env assignments. Tracing stays off.
set +x

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT="$(cd "${SCRIPT_DIR}/.." && pwd)"
# shellcheck source=lib/encryption-key.sh
source "${SCRIPT_DIR}/lib/encryption-key.sh"
# shellcheck source=lib/restic-access.sh
source "${SCRIPT_DIR}/lib/restic-access.sh"
# shellcheck source=lib/surreal-throwaway.sh
source "${SCRIPT_DIR}/lib/surreal-throwaway.sh"

umask 077

# Runs inside the site-server container (/bin/sh, not bash). The database
# password is expanded there from the container environment and passed to
# curl on stdin. It is not an argument of podman or curl.
SITE_HTTP_SH=$(cat <<'EOS'
set -eu
mode=$1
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
    hdr=$(mktemp)
    body=$(mktemp)
    # shellcheck disable=SC2329
    cleanup_files() { rm -f "$hdr" "$body" "$hdr.len"; }
    trap cleanup_files EXIT
    printf '%s\n' "$auth" | curl -sS -f -K - \
      -D "$hdr" \
      -o "$body" \
      -H "surreal-ns: $ns" \
      -H "surreal-db: $db" \
      -H "Accept: text/plain" \
      --max-time 600 \
      "http://surrealdb:8000/export"
    cl=""
    if tr -d '\r' < "$hdr" | grep -i '^content-length:' > "$hdr.len"; then
      cl=$(tail -n 1 "$hdr.len" | awk '{ print $2 }')
    fi
    sz=$(wc -c < "$body" | tr -d ' ')
    if [ -n "$cl" ] && [ "$cl" != "$sz" ]; then
      echo "error: export body is ${sz} bytes but Content-Length is ${cl}" >&2
      exit 1
    fi
    cat "$body"
    ;;
  sql)
    if [ -z "${2:-}" ]; then
      echo "error: sql mode needs a statement." >&2
      exit 1
    fi
    printf '%s\n' "$auth" | curl -sS -f -K - \
      -H "surreal-ns: $ns" \
      -H "surreal-db: $db" \
      -H "Accept: application/json" \
      -H "Content-Type: text/plain" \
      --data-binary "$2" \
      --max-time 120 \
      "http://surrealdb:8000/sql"
    ;;
  *)
    echo "error: refusing query mode ${mode}. The backup only exports." >&2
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

# SurrealDB 3.2.3 writes no end-of-export marker. A finished body ends on
# the last statement. A failed export task still returns HTTP 200 with a
# complete chunked body, so the file, the container log, and the live
# counts are what fail the night.
check_export_file() {
    local file="$1"
    if ! looks_like_surql_export "${file}"; then
        echo "error: database export is not a SurrealQL export." >&2
        return 1
    fi
    if ! export_sections_paired "${file}"; then
        return 1
    fi
    if ! grep -a -q '^-- TABLE DATA: ' "${file}"; then
        echo "error: export has no tables." >&2
        return 1
    fi
}

check_export_log() {
    local since="$1"
    local err="${STAGE_ROOT}/db-log.err"
    local log="${STAGE_ROOT}/db-log.txt"
    if ! podman logs --since "${since}" "${SCUFFED_DB_CONTAINER}" >"${log}" 2>"${err}"; then
        echo "error: could not read logs from ${SCUFFED_DB_CONTAINER}. Refusing the export." >&2
        cat "${err}" >&2
        return 1
    fi
    if grep -F -q 'Export task failed' "${log}" "${err}"; then
        echo "error: ${SCUFFED_DB_CONTAINER} logged Export task failed during the export." >&2
        return 1
    fi
    rm -f "${log}" "${err}"
}

write_live_counts() {
    local info="${STAGE_ROOT}/live-info.json"
    local tables="${STAGE_ROOT}/live-tables"
    local one="${STAGE_ROOT}/live-count.json"
    local table count_value
    if ! run_in_site sql 'INFO FOR DB;' > "${info}"; then
        echo "error: live INFO FOR DB failed." >&2
        return 1
    fi
    require_statements_ok "${info}" 200 "live INFO FOR DB" || return 1
    if ! python3 -B - "${info}" > "${tables}" <<'PY'
import json, sys
body = json.load(open(sys.argv[1], encoding="utf-8"))
tables = body[0].get("result", {}).get("tables")
if not isinstance(tables, dict):
    sys.exit("live INFO FOR DB did not return a tables object")
if not tables:
    sys.exit("live database has no tables")
for name in tables:
    print(name)
PY
    then
        return 1
    fi
    : > "${STAGE_ROOT}/live-counts.tsv" || return 1
    while IFS= read -r table || [[ -n "${table}" ]]; do
        [[ -z "${table}" ]] && continue
        if [[ ! "${table}" =~ ^[A-Za-z_][A-Za-z0-9_]*$ ]]; then
            echo "error: refusing unexpected live table name." >&2
            return 1
        fi
        if ! run_in_site sql "SELECT count() FROM ${table} GROUP ALL;" > "${one}"; then
            echo "error: live count failed for ${table}." >&2
            return 1
        fi
        require_statements_ok "${one}" 200 "live count ${table}" || return 1
        count_value="$(python3 -B - "${one}" <<'PY'
import json, sys
body = json.load(open(sys.argv[1], encoding="utf-8"))
result = body[0].get("result")
if not isinstance(result, list) or len(result) != 1 or not isinstance(result[0], dict):
    sys.exit("count query did not return one row")
n = result[0].get("count")
if isinstance(n, bool) or not isinstance(n, int) or n < 0:
    sys.exit("count is not an integer")
print(n)
PY
)" || return 1
        printf '%s\t%s\n' "${table}" "${count_value}" >> "${STAGE_ROOT}/live-counts.tsv" || return 1
    done < "${tables}"
}

counts_match_live() {
    python3 -B - "${STAGE_ROOT}/live-counts.tsv" "$1" <<'PY'
import sys
def load(path):
    out = {}
    for line in open(path, encoding="utf-8"):
        line = line.rstrip("\n")
        if not line:
            continue
        name, raw = line.split("\t", 1)
        out[name] = int(raw)
    return out
live, got = load(sys.argv[1]), load(sys.argv[2])
if live != got:
    for name in sorted(set(live) | set(got)):
        if live.get(name) != got.get(name):
            print("error: %s: live %s, export %s" % (name, live.get(name), got.get(name)), file=sys.stderr)
    sys.exit(1)
PY
}

export_once() {
    local since
    since="$(date -Iseconds)"
    rm -f "${EXPORT_TMP}"
    if ! run_in_site export > "${EXPORT_TMP}"; then
        rm -f "${EXPORT_TMP}"
        echo "error: database export request failed (curl /export in ${SCUFFED_SITE_CONTAINER})." >&2
        return 1
    fi
    if [[ ! -s "${EXPORT_TMP}" ]]; then
        rm -f "${EXPORT_TMP}"
        echo "error: database export is empty (0 bytes)." >&2
        return 1
    fi
    if ! check_export_file "${EXPORT_TMP}"; then
        rm -f "${EXPORT_TMP}"
        return 1
    fi
    if ! check_export_log "${since}"; then
        rm -f "${EXPORT_TMP}"
        return 1
    fi
    mv "${EXPORT_TMP}" "${EXPORT_FILE}"
    chmod 600 "${EXPORT_FILE}"
}

# The ping URL goes to curl's config on stdin, not argv. No URL, no ping.
ping_hc() {
    local suffix="${1:-}"
    local url esc
    [[ -n "${HEALTHCHECKS_URL:-}" ]] || return 0
    url="${HEALTHCHECKS_URL}${suffix}"
    esc="$(printf '%s' "${url}" | sed 's/\\/\\\\/g; s/"/\\"/g')"
    printf 'url = "%s"\n' "${esc}" | curl -fsS --retry 3 --max-time 10 -K - -o /dev/null || true
}

# Run podman and keep its stderr. A failure is printed. A missing optional
# volume ("no such volume") returns 1 with no output.
podman_stdout() {
    local err="${STAGE_ROOT}/podman-err.txt"
    local out="${STAGE_ROOT}/podman-out.txt"
    mkdir -p "${STAGE_ROOT}"
    if ! podman "$@" >"${out}" 2>"${err}"; then
        echo "error: podman $* failed" >&2
        cat "${err}" >&2
        rm -f "${err}" "${out}"
        return 1
    fi
    cat "${out}"
    rm -f "${err}" "${out}"
}

podman_stdout_optional() {
    local err="${STAGE_ROOT}/podman-err.txt"
    local out="${STAGE_ROOT}/podman-out.txt"
    mkdir -p "${STAGE_ROOT}"
    if podman "$@" >"${out}" 2>"${err}"; then
        cat "${out}"
        rm -f "${err}" "${out}"
        return 0
    fi
    if grep -qi 'no such volume' "${err}"; then
        rm -f "${err}" "${out}"
        return 1
    fi
    echo "error: podman $* failed" >&2
    cat "${err}" >&2
    rm -f "${err}" "${out}"
    return 2
}

# The running container's mount is the volume. A stale volume with a similar
# name is not used. Two mounts at the same destination is an error.
resolve_mounted_volume() {
    local container="$1"
    local dest="$2"
    local label="$3"
    local name dest_found got path
    got=""
    while IFS='|' read -r name dest_found; do
        [[ -n "${name}" ]] || continue
        [[ "${dest_found}" == "${dest}" ]] || continue
        if [[ -n "${got}" ]]; then
            echo "error: ${label} is mounted more than once on ${container} (${got} and ${name})." >&2
            return 1
        fi
        got="${name}"
    done < <(podman_stdout inspect "${container}" --format '{{range .Mounts}}{{.Name}}|{{.Destination}}{{"\n"}}{{end}}')
    if [[ -z "${got}" ]]; then
        echo "error: ${container} has no mount at ${dest} (${label})." >&2
        return 1
    fi
    path="$(podman_stdout volume inspect "${got}" --format '{{.Mountpoint}}')" || return 1
    if [[ -z "${path}" || ! -d "${path}" ]]; then
        echo "error: volume ${got} for ${label} has no mountpoint." >&2
        return 1
    fi
    printf '%s\n' "${path}"
}

# Optional volume. Only the exact name, or the project-prefixed exact name.
# Both existing is ambiguous and is refused. No suffix search.
resolve_exact_volume() {
    local suffix="$1"
    local name path found_path="" found_name="" vol_rc
    for name in "${suffix}" "scuffed-crew_${suffix}"; do
        vol_rc=0
        path="$(podman_stdout_optional volume inspect "${name}" --format '{{.Mountpoint}}')" || vol_rc=$?
        if [[ "${vol_rc}" -eq 2 ]]; then
            return 2
        fi
        if [[ "${vol_rc}" -eq 0 && -n "${path}" && -d "${path}" ]]; then
            if [[ -n "${found_path}" ]]; then
                echo "error: ${suffix} matches both ${found_name} and ${name}." >&2
                return 2
            fi
            found_path="${path}"
            found_name="${name}"
        fi
    done
    [[ -n "${found_path}" ]] || return 1
    printf '%s\n' "${found_path}"
}

backup_weekday() {
    if [[ -n "${SCUFFED_BACKUP_WDAY:-}" ]]; then
        printf '%s\n' "${SCUFFED_BACKUP_WDAY}"
    else
        TZ=Europe/Oslo date +%u
    fi
}

# Fixed paths so restic forget groups nights together. mktemp paths made
# every snapshot its own group under the default --group-by host,paths.
STAGE_ROOT="${SCUFFED_BACKUP_STAGE:-/var/lib/scuffed-crew/backup-stage}"
EXPORT_DIR=""
SECRETS_STAGE=""
hc_failed=0
cleanup() {
    remove_count_container || true
    [[ -n "${EXPORT_DIR}" ]] && rm -rf "${EXPORT_DIR}"
    [[ -n "${SECRETS_STAGE}" ]] && rm -rf "${SECRETS_STAGE}"
    rm -f "${STAGE_ROOT}/restic-stderr.txt" "${STAGE_ROOT}/podman-err.txt" "${STAGE_ROOT}/podman-out.txt" \
        "${STAGE_ROOT}/db-log.txt" "${STAGE_ROOT}/db-log.err" \
        "${STAGE_ROOT}/counts.tsv" "${STAGE_ROOT}/live-counts.tsv"
    if [[ "${hc_failed}" == 1 ]]; then
        ping_hc /fail
    fi
}

# Take the lock before any ping. A run that finds it held exits 75, which
# the service treats as success, so there is no /fail and no OnFailure ping.
LOCK_FILE="${SCUFFED_BACKUP_LOCK:-${STAGE_ROOT}.lock}"
mkdir -p "$(dirname "${LOCK_FILE}")"
exec 9>"${LOCK_FILE}"
if ! flock -n 9; then
    echo "backup: another run holds ${LOCK_FILE}. This run exits without a healthchecks ping." >&2
    exit 75
fi
# If the ping URL is already in the environment, arm the trap before the
# env file is read. A bad env file then pings the backup URL.
armed=0
if [[ -n "${HEALTHCHECKS_URL:-}" ]]; then
    hc_failed=1
    trap cleanup EXIT
    ping_hc "/start"
    armed=1
fi
apply_backup_env_file
if [[ -z "${HEALTHCHECKS_URL:-}" ]]; then
    echo "backup: HEALTHCHECKS_URL is unset or empty, monitoring pings are disabled." >&2
    trap cleanup EXIT
elif [[ "${armed}" -ne 1 ]]; then
    hc_failed=1
    trap cleanup EXIT
    ping_hc "/start"
fi
EXPORT_DIR="${STAGE_ROOT}/export"
SECRETS_STAGE="${STAGE_ROOT}/secrets"
rm -rf "${EXPORT_DIR}" "${SECRETS_STAGE}"
mkdir -p "${EXPORT_DIR}" "${SECRETS_STAGE}"
chmod 700 "${STAGE_ROOT}" "${EXPORT_DIR}" "${SECRETS_STAGE}"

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
if ! sweep_throwaway_containers; then
    exit 1
fi

echo "$(date -Iseconds) Starting backup..."
echo "Leaving hero-icons-data out of this snapshot (needs a separate yes from FrozenTear)."
echo "Leaving packs-data out of this snapshot (the copy of record is the pack build)."

# 1. Read live counts, then export. Rows can be written during the export
#    and that window is not bounded, so a mismatch retries the pair once.
EXPORT_FILE="${EXPORT_DIR}/${SURREAL_NS}_${SURREAL_DB}.surql"
EXPORT_TMP="${EXPORT_DIR}/.export.partial"
COUNTS_FILE="${STAGE_ROOT}/counts.tsv"
# The throwaway imports into this same reference. The manifest records it
# below, so after a 4.x cutover the count follows the export format.
IMAGE_REF="$(podman inspect "${SCUFFED_DB_CONTAINER}" --format '{{.ImageName}}' 2>/dev/null || true)"
if [[ -z "${IMAGE_REF}" || "${IMAGE_REF}" == "<no value>" ]]; then
    IMAGE_REF="$(podman inspect "${SCUFFED_DB_CONTAINER}" --format '{{.Config.Image}}' 2>/dev/null || true)"
fi
if [[ -z "${IMAGE_REF}" || "${IMAGE_REF}" == "<no value>" ]]; then
    echo "error: could not read the image of ${SCUFFED_DB_CONTAINER}." >&2
    exit 1
fi
attempt=1
while true; do
    echo "Reading live row counts from ${SURREAL_NS}/${SURREAL_DB}..."
    if ! write_live_counts; then
        exit 1
    fi
    echo "Exporting ${SURREAL_NS}/${SURREAL_DB} via HTTP /export in ${SCUFFED_SITE_CONTAINER}..."
    if ! export_once; then
        exit 1
    fi
    echo "Export saved ($(wc -c < "${EXPORT_FILE}" | tr -d '[:space:]') bytes)."
    echo "Counting rows by importing the export into a throwaway SurrealDB (${IMAGE_REF})..."
    if ! surreal_throwaway_counts "${IMAGE_REF}" "${EXPORT_FILE}" "${SURREAL_NS}" "${SURREAL_DB}" "${COUNTS_FILE}" "scuffed-backup-count-$$"; then
        echo "error: could not count the export on a throwaway SurrealDB." >&2
        exit 1
    fi
    if counts_match_live "${COUNTS_FILE}"; then
        break
    fi
    if [[ "${attempt}" -ge 2 ]]; then
        echo "error: export row counts do not match the live database after one retry." >&2
        echo "  Rows written during the export are not bounded, so a mismatch fails the night." >&2
        exit 1
    fi
    echo "Export counts differ from the live database. Retrying the export once."
    attempt=2
done

# 2. The image tag recorded below is still the running container.
MANIFEST="${EXPORT_DIR}/manifest.json"
GENERATED_AT="$(date -Iseconds)"
python3 -B - "${IMAGE_REF}" "${SURREAL_NS}" "${SURREAL_DB}" "${GENERATED_AT}" "${COUNTS_FILE}" "${EXPORT_FILE}" "${MANIFEST}" <<'PY'
import hashlib, json, sys
image, ns, db, generated, counts_path, export_path, dest = sys.argv[1:]
tag = ""
ref = image.split("@", 1)[0]
leaf = ref.rsplit("/", 1)[-1]
if ":" in leaf:
    tag = leaf.rsplit(":", 1)[-1]
tables = {}
with open(counts_path, encoding="utf-8") as fh:
    for line in fh:
        line = line.rstrip("\n")
        if not line:
            continue
        name, raw = line.split("\t", 1)
        tables[name] = int(raw)
if not tables:
    sys.exit("manifest has no tables")
doc = {
    "surrealdb_image": image,
    "surrealdb_image_tag": tag,
    "namespace": ns,
    "database": db,
    "generated_at": generated,
    "export_sha256": hashlib.sha256(open(export_path, "rb").read()).hexdigest(),
    "tables": tables,
}
with open(dest, "w", encoding="utf-8") as fh:
    json.dump(doc, fh, indent=2, sort_keys=True)
    fh.write("\n")
PY
chmod 600 "${MANIFEST}"
echo "Manifest written ($(wc -l < "${MANIFEST}" | tr -d '[:space:]') lines, image ${IMAGE_REF})."

# 3. surrealdb-data, uploads-data, and reports-data are required.
#    strfry-data is optional. hero-icons-data and packs-data stay out.
require_mounted() {
    local label="$1"
    local container="$2"
    local dest="$3"
    local path
    if ! path="$(resolve_mounted_volume "${container}" "${dest}" "${label}")"; then
        echo "error: required volume ${label} was not found. Refusing a partial backup." >&2
        exit 1
    fi
    printf '%s\n' "${path}"
}

BACKUP_PATHS=("${EXPORT_DIR}")
SURREAL_VOL="$(require_mounted surrealdb-data "${SCUFFED_DB_CONTAINER}" /data)"
BACKUP_PATHS+=("${SURREAL_VOL}")
echo "Including surrealdb-data from ${SURREAL_VOL}"
UPLOADS_VOL="$(require_mounted uploads-data "${SCUFFED_SITE_CONTAINER}" /app/data/uploads)"
BACKUP_PATHS+=("${UPLOADS_VOL}")
echo "Including uploads-data from ${UPLOADS_VOL}"
REPORTS_VOL="$(require_mounted reports-data "${SCUFFED_SITE_CONTAINER}" /app/data/reports)"
BACKUP_PATHS+=("${REPORTS_VOL}")
echo "Including reports-data from ${REPORTS_VOL}"
strfry_rc=0
STRFRY_PATH="$(resolve_exact_volume strfry-data)" || strfry_rc=$?
if [[ "${strfry_rc}" -eq 0 ]]; then
    BACKUP_PATHS+=("${STRFRY_PATH}")
    echo "Including strfry-data from ${STRFRY_PATH}"
elif [[ "${strfry_rc}" -eq 2 ]]; then
    exit 1
else
    echo "strfry-data is not present. Skipping it."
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
# The .surql is the restore source. The volume paths are a hot copy:
# RocksDB compaction can change files while restic reads them. Exit 3 means
# restic stored a snapshot but some files were incomplete. That is a warning,
# not a failed night, because the export file was written before restic ran.
echo "Running restic backup..."
RESTIC_LOG="${STAGE_ROOT}/restic-stderr.txt"
rm -f "${RESTIC_LOG}"
set +e
restic_invoke backup \
    --tag scuffed-crew \
    --tag surrealdb \
    --tag secrets \
    "${BACKUP_PATHS[@]}" 2>"${RESTIC_LOG}"
restic_rc=$?
set -e
if [[ -s "${RESTIC_LOG}" ]]; then
    cat "${RESTIC_LOG}" >&2
fi
# Exit 3 means at least one file could not be read. Accept that only when
# every reported path is under the surrealdb-data mount. An unreadable
# uploads or reports file fails the night. The .surql is the restore source
# for the database. It does not replace uploads or reports.
if [[ "${restic_rc}" -eq 3 ]]; then
    python3 - "${RESTIC_LOG}" "${SURREAL_VOL}" <<'PY'
import sys
log = open(sys.argv[1], encoding="utf-8", errors="replace").read()
surreal = sys.argv[2].rstrip("/")
paths = []
token = ""
for ch in log:
    if ch.isspace() or ch in "\"'":
        if token.startswith("/"):
            paths.append(token.rstrip(":,)"))
        token = ""
    else:
        token += ch
if token.startswith("/"):
    paths.append(token.rstrip(":,)"))
saw_surreal = False
for path in paths:
    if path == surreal or path.startswith(surreal + "/"):
        saw_surreal = True
        continue
    sys.exit("restic could not read " + path + ", which is not under surrealdb-data")
if not saw_surreal:
    sys.exit("restic exit 3 did not name a surrealdb-data path")
PY
    echo "warning: restic exit 3 while reading surrealdb-data. That volume is a hot copy. The .surql export is the restore source for the database." >&2
elif [[ "${restic_rc}" -ne 0 ]]; then
    rm -f "${RESTIC_LOG}"
    echo "error: restic backup failed (${restic_rc})." >&2
    exit "${restic_rc}"
fi
rm -f "${RESTIC_LOG}"

# 5. Weekly prune. --group-by host,tags so a stable tag groups every night.
#    Paths are also fixed (backup-stage), which keeps the default grouping
#    from splitting one host into a group per mktemp directory.
if [[ "$(backup_weekday)" == "7" ]]; then
    echo "Sunday in Europe/Oslo: restic forget --prune (14 daily, 8 weekly, 6 monthly)."
    restic_invoke forget \
        --group-by host,tags \
        --prune \
        --tag scuffed-crew \
        --keep-daily 14 \
        --keep-weekly 8 \
        --keep-monthly 6
else
    echo "Skipping restic forget --prune until Sunday (Europe/Oslo)."
fi

ok_marker="${SCUFFED_BACKUP_OK:-/run/scuffed-crew/backup.ok}"
mkdir -p "$(dirname "${ok_marker}")"
: > "${ok_marker}"
echo "$(date -Iseconds) Backup complete."
hc_failed=0
ping_hc
