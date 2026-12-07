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
# from that export, not from a second query against the live database.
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
# Environment (required):
#   HEALTHCHECKS_URL            Ping URL for this backup (no trailing slash).
#                               The script refuses to run without it.
#
# Environment (optional):
#   SCUFFED_DB_CONTAINER        Default: scuffed-crew-surrealdb-1
#   SCUFFED_SITE_CONTAINER      Default: scuffed-crew_site-server_1
#   SCUFFED_SECRETS_FILE        Override the secrets.env path (tests)
#   SCUFFED_BACKUP_ENV_FILE     Override the backup env file (tests)
#   SCUFFED_BACKUP_STAGE        Fixed staging directory. Default:
#                               /var/lib/scuffed-crew/backup-stage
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

# Reads /etc/scuffed-crew/backup.env when those variables are not already
# set (systemd EnvironmentFile or the caller wins). See apply_backup_env_file.
apply_backup_env_file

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

# The ping URL goes to curl's config on stdin, not argv.
ping_hc() {
    local suffix="${1:-}"
    local url esc
    url="${HEALTHCHECKS_URL}${suffix}"
    esc="$(printf '%s' "${url}" | sed 's/\\/\\\\/g; s/"/\\"/g')"
    printf 'url = "%s"\n' "${esc}" | curl -fsS --retry 3 --max-time 10 -K - -o /dev/null || true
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

# Fixed paths so restic forget groups nights together. mktemp paths made
# every snapshot its own group under the default --group-by host,paths.
STAGE_ROOT="${SCUFFED_BACKUP_STAGE:-/var/lib/scuffed-crew/backup-stage}"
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

if [[ -z "${HEALTHCHECKS_URL:-}" ]]; then
    echo "error: HEALTHCHECKS_URL is required so a failed backup can ping /fail." >&2
    exit 1
fi
hc_failed=1
trap cleanup EXIT
ping_hc "/start"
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

# 2. Row counts come from the export text, so a write after the export
# cannot disagree with the manifest. The image tag is the running container.
echo "Writing row-count manifest from the export..."
IMAGE_REF="$(podman inspect "${SCUFFED_DB_CONTAINER}" --format '{{.ImageName}}' 2>/dev/null || true)"
if [[ -z "${IMAGE_REF}" || "${IMAGE_REF}" == "<no value>" ]]; then
    IMAGE_REF="$(podman inspect "${SCUFFED_DB_CONTAINER}" --format '{{.Config.Image}}' 2>/dev/null || true)"
fi
if [[ -z "${IMAGE_REF}" || "${IMAGE_REF}" == "<no value>" ]]; then
    echo "error: could not read the image of ${SCUFFED_DB_CONTAINER}." >&2
    exit 1
fi

MANIFEST="${EXPORT_DIR}/manifest.json"
GENERATED_AT="$(date -Iseconds)"
python3 - "${EXPORT_FILE}" "${IMAGE_REF}" "${SURREAL_NS}" "${SURREAL_DB}" "${GENERATED_AT}" "${MANIFEST}" <<'PY'
import json, re, sys
path, image, ns, db, generated, dest = sys.argv[1:]
text = open(path, "r", encoding="utf-8", errors="replace").read()
ident = re.compile(r"^[A-Za-z_][A-Za-z0-9_]*$")
tables = {}

def add_table(name):
    if not ident.match(name):
        sys.exit("refusing unexpected table name in the export")
    tables.setdefault(name, 0)

for match in re.finditer(
    r"(?m)^DEFINE TABLE(?:\s+IF\s+NOT\s+EXISTS|\s+OVERWRITE)?\s+`?([A-Za-z_][A-Za-z0-9_]*)`?",
    text,
):
    add_table(match.group(1))

def skip_ws(i):
    while i < len(text) and text[i].isspace():
        i += 1
    return i

def scan_value(i, end_chars):
    """Return the index just after a value that starts at i."""
    i = skip_ws(i)
    if i >= len(text):
        return i
    ch = text[i]
    if ch in "{[":
        return skip_bracket(i)
    if ch in "'\"`":
        return skip_string(i)
    while i < len(text) and text[i] not in end_chars:
        i += 1
    return i

def skip_string(i):
    quote = text[i]
    i += 1
    while i < len(text):
        if text[i] == "\\":
            i += 2
            continue
        if text[i] == quote:
            return i + 1
        i += 1
    sys.exit("unterminated string in the export")

def skip_bracket(i):
    open_ch = text[i]
    close_ch = "}" if open_ch == "{" else "]"
    depth = 0
    while i < len(text):
        ch = text[i]
        if ch in "'\"`":
            i = skip_string(i)
            continue
        if ch == open_ch:
            depth += 1
        elif ch == close_ch:
            depth -= 1
            if depth == 0:
                return i + 1
        elif ch == "{" or ch == "[":
            i = skip_bracket(i)
            continue
        i += 1
    sys.exit("unterminated bracket in the export")

def count_array(i):
    """i points at '['. Count top-level objects and values."""
    if text[i] != "[":
        sys.exit("expected an insert array")
    i += 1
    count = 0
    while True:
        i = skip_ws(i)
        if i >= len(text):
            sys.exit("unterminated insert array")
        if text[i] == "]":
            return count, i + 1
        count += 1
        i = scan_value(i, ",]")
        i = skip_ws(i)
        if i < len(text) and text[i] == ",":
            i += 1
            continue
        if i < len(text) and text[i] == "]":
            return count, i + 1
        sys.exit("bad insert array")

pos = 0
while True:
    match = re.search(r"INSERT\s+INTO\s+`?([A-Za-z_][A-Za-z0-9_]*)`?", text[pos:], re.I)
    if not match:
        break
    name = match.group(1)
    add_table(name)
    cursor = skip_ws(pos + match.end())
    if cursor >= len(text):
        break
    if text[cursor] == "[":
        added, pos = count_array(cursor)
        tables[name] += added
    elif text[cursor] == "{":
        tables[name] += 1
        pos = skip_bracket(cursor)
    else:
        sys.exit("refusing an INSERT that is not a record or an array")

tag = ""
ref = image.split("@", 1)[0]
leaf = ref.rsplit("/", 1)[-1]
if ":" in leaf:
    tag = leaf.rsplit(":", 1)[-1]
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
echo "Manifest written ($(wc -l < "${MANIFEST}" | tr -d '[:space:]') lines, image ${IMAGE_REF})."

# 3. surrealdb-data, uploads-data, and reports-data are required.
#    strfry-data is optional. hero-icons-data and packs-data stay out.
require_volume() {
    local suffix="$1"
    local path
    if ! path="$(resolve_volume "${suffix}")"; then
        echo "error: required volume ${suffix} was not found. Refusing a partial backup." >&2
        exit 1
    fi
    BACKUP_PATHS+=("${path}")
    echo "Including ${suffix} from ${path}"
}

BACKUP_PATHS=("${EXPORT_DIR}")
require_volume surrealdb-data
require_volume uploads-data
require_volume reports-data
if STRFRY_PATH="$(resolve_volume strfry-data)"; then
    BACKUP_PATHS+=("${STRFRY_PATH}")
    echo "Including strfry-data from ${STRFRY_PATH}"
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
set +e
restic_invoke backup \
    --tag scuffed-crew \
    --tag surrealdb \
    --tag secrets \
    "${BACKUP_PATHS[@]}"
restic_rc=$?
set -e
if [[ "${restic_rc}" -eq 3 ]]; then
    echo "warning: restic exit 3 (files changed during the read). The volume copies are a hot copy. The .surql export is the restore source." >&2
elif [[ "${restic_rc}" -ne 0 ]]; then
    echo "error: restic backup failed (${restic_rc})." >&2
    exit "${restic_rc}"
fi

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

echo "$(date -Iseconds) Backup complete."
hc_failed=0
ping_hc
