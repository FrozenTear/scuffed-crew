#!/usr/bin/env bash
# Prove the latest scuffed-crew snapshot can be restored.
#
# After each backup this script:
#   1. Restores only the .surql, manifest.json, secrets.env, and
#      encryption-key.fingerprint from the latest snapshot.
#   2. Starts a throwaway SurrealDB container on the image recorded in the
#      snapshot manifest. The port is bound to 127.0.0.1 only. The container
#      is not attached to the compose network, so it cannot reach the live
#      database.
#   3. Imports the .surql over HTTP POST /import.
#   4. Compares per-table row counts with the manifest.
#   5. Runs scripts/check-restore-key.sh, then compares that fingerprint with
#      the key loaded in the running site-server container.
#   6. On Sundays (Europe/Oslo) runs `restic check --read-data-subset=10%`.
#
# The temp directory and the throwaway container are removed on every exit,
# including failure. Nothing here writes to the live database. The live
# containers are never stopped, removed, or imported into.
#
# Reads /etc/scuffed-crew/backup.env when RESTIC_* and SFTP_COMMAND are unset.
# SFTP_COMMAND, when set, is passed to every restic call.
#   HEALTHCHECKS_RESTORE_URL   Required ping URL (no trailing slash)
#   SCUFFED_BACKUP_WDAY        1-7 test override. Leave unset on the server.
#
# `surreal is-ready` over HTTP returns "Method not allowed" on SurrealDB
# 3.2.3, so readiness is GET /version on the throwaway only.

set -euo pipefail
set +x

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
# load_restic_access refuses a password file inside this tree.
ROOT="$(cd "${SCRIPT_DIR}/.." && pwd)"
export ROOT
# shellcheck source=lib/restic-access.sh
source "${SCRIPT_DIR}/lib/restic-access.sh"

umask 077

# The ping URL goes to curl's config on stdin, not argv.
ping_hc() {
    local suffix="${1:-}"
    local url esc
    url="${HEALTHCHECKS_RESTORE_URL}${suffix}"
    esc="$(printf '%s' "${url}" | sed 's/\\/\\\\/g; s/"/\\"/g')"
    printf 'url = "%s"\n' "${esc}" | curl -fsS --retry 3 --max-time 10 -K - -o /dev/null || true
}

backup_weekday() {
    if [[ -n "${SCUFFED_BACKUP_WDAY:-}" ]]; then
        printf '%s\n' "${SCUFFED_BACKUP_WDAY}"
    else
        TZ=Europe/Oslo date +%u
    fi
}

# Credentials go to curl on stdin, never on the command line.
# Return curl's status. Callers sometimes use `||`, which disables set -e
# inside this function, so a later `unset` must not hide a failed curl.
curl_with_user() {
    local user="$1"
    local pass="$2"
    shift 2
    local u p rc
    u="$(printf '%s' "${user}" | sed 's/\\/\\\\/g; s/"/\\"/g')"
    p="$(printf '%s' "${pass}" | sed 's/\\/\\\\/g; s/"/\\"/g')"
    printf 'user = "%s:%s"\n' "${u}" "${p}" | curl -sS -f -K - "$@"
    rc=$?
    unset u p
    return "${rc}"
}

WORK=""
THROW_NAME=""
hc_failed=0

remove_throwaway() {
    [[ -n "${THROW_NAME}" ]] || return 0
    case "${THROW_NAME}" in
        scuffed-restore-check-*) ;;
        *)
            echo "error: refusing to remove unexpected container ${THROW_NAME}" >&2
            return 1
            ;;
    esac
    podman rm -f "${THROW_NAME}" >/dev/null 2>&1 || true
}

cleanup() {
    local rc=$?
    remove_throwaway || true
    if [[ -n "${WORK}" ]]; then
        rm -rf "${WORK}"
    fi
    if [[ "${hc_failed}" == 1 ]]; then
        ping_hc /fail
    fi
    exit "${rc}"
}

sql_count() {
    local json="$1"
    python3 - "${json}" <<'PY'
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
}

# Arm the trap before the env-file, restic, and tool checks when the ping URL
# is already in the environment, so those failures ping /fail.
armed=0
if [[ -n "${HEALTHCHECKS_RESTORE_URL:-}" ]]; then
    hc_failed=1
    trap cleanup EXIT
    ping_hc "/start"
    armed=1
fi
apply_backup_env_file
if [[ -z "${HEALTHCHECKS_RESTORE_URL:-}" ]]; then
    echo "error: HEALTHCHECKS_RESTORE_URL is required so a failed restore check can ping /fail." >&2
    exit 1
fi
if [[ "${armed}" -ne 1 ]]; then
    hc_failed=1
    trap cleanup EXIT
    ping_hc "/start"
fi
if ! load_restic_access; then
    exit 1
fi
command -v python3 >/dev/null 2>&1 || {
    echo "error: python3 is required on the host for the restore check." >&2
    exit 1
}
command -v podman >/dev/null 2>&1 || {
    echo "error: podman is required." >&2
    exit 1
}
command -v curl >/dev/null 2>&1 || {
    echo "error: curl is required." >&2
    exit 1
}
command -v restic >/dev/null 2>&1 || {
    echo "error: restic is required." >&2
    exit 1
}
echo "$(date -Iseconds) Starting restore check..."

WORK="$(mktemp -d)"
chmod 700 "${WORK}"
RESTORE_DIR="${WORK}/restore"
DATA_DIR="${WORK}/db"
mkdir -p "${RESTORE_DIR}" "${DATA_DIR}"
THROW_NAME="scuffed-restore-check-$$"

# Only the four files this check reads. Do not unpack volume trees onto
# the live host.
echo "Restoring the export, manifest, and secrets from the latest snapshot..."
restic_invoke restore latest --tag scuffed-crew --target "${RESTORE_DIR}" \
    --include '**/*.surql' \
    --include '**/manifest.json' \
    --include '**/secrets.env' \
    --include '**/encryption-key.fingerprint'

mapfile -t SURQLS < <(find "${RESTORE_DIR}" -name '*.surql' -type f | sort)
if [[ "${#SURQLS[@]}" -ne 1 ]]; then
    echo "error: expected one .surql in the snapshot, found ${#SURQLS[@]}." >&2
    exit 1
fi
SURQL="${SURQLS[0]}"

mapfile -t MANIFESTS < <(find "${RESTORE_DIR}" -name 'manifest.json' -type f | sort)
if [[ "${#MANIFESTS[@]}" -ne 1 ]]; then
    echo "error: expected one manifest.json in the snapshot, found ${#MANIFESTS[@]}." >&2
    exit 1
fi
MANIFEST="${MANIFESTS[0]}"

mapfile -t FPS < <(find "${RESTORE_DIR}" -name 'encryption-key.fingerprint' -type f | sort)
mapfile -t SECRETS < <(find "${RESTORE_DIR}" -name 'secrets.env' -type f | sort)
if [[ "${#FPS[@]}" -ne 1 || "${#SECRETS[@]}" -ne 1 ]]; then
    echo "error: snapshot is missing secrets.env or encryption-key.fingerprint." >&2
    exit 1
fi
FP_FILE="${FPS[0]}"
SECRETS_FILE="${SECRETS[0]}"

eval "$(python3 - "${MANIFEST}" <<'PY'
import json, shlex, sys
with open(sys.argv[1], "r", encoding="utf-8") as fh:
    doc = json.load(fh)
image = doc.get("surrealdb_image") or ""
ns = doc.get("namespace") or ""
db = doc.get("database") or ""
tables = doc.get("tables")
if not image or not ns or not db or not isinstance(tables, dict):
    sys.exit("manifest is missing image, namespace, database, or tables")
if not all(isinstance(k, str) and k.isidentifier() and isinstance(v, int) and not isinstance(v, bool) and v >= 0 for k, v in tables.items()):
    sys.exit("manifest tables are not a map of names to counts")
print("SURREAL_IMAGE=" + shlex.quote(image))
print("SURREAL_NS=" + shlex.quote(ns))
print("SURREAL_DB=" + shlex.quote(db))
PY
)"

echo "Throwaway SurrealDB ${SURREAL_IMAGE} on 127.0.0.1 (not the compose network)..."
THROW_PASS="$(od -An -tx1 -N 18 /dev/urandom | tr -d ' \n')"
ENV_FILE="${WORK}/throwaway.env"
printf 'SURREAL_USER=root\nSURREAL_PASS=%s\n' "${THROW_PASS}" > "${ENV_FILE}"
chmod 600 "${ENV_FILE}"

# Default podman network only. Do not pass the compose network: that
# network can route to the live database.
podman run -d \
    --name "${THROW_NAME}" \
    --pull=never \
    --user 0:0 \
    -p "127.0.0.1::8000" \
    -v "${DATA_DIR}:/data" \
    --env-file "${ENV_FILE}" \
    "${SURREAL_IMAGE}" \
    start rocksdb:/data/scuffed.db >/dev/null

PORT="$(podman inspect "${THROW_NAME}" --format '{{(index (index .NetworkSettings.Ports "8000/tcp") 0).HostPort}}')"
if [[ -z "${PORT}" || ! "${PORT}" =~ ^[0-9]+$ ]]; then
    echo "error: throwaway container has no localhost port." >&2
    exit 1
fi

ready=0
for _ in $(seq 1 60); do
    if curl -sS -f --max-time 2 "http://127.0.0.1:${PORT}/version" >/dev/null 2>&1; then
        ready=1
        break
    fi
    sleep 1
done
if [[ "${ready}" != 1 ]]; then
    echo "error: throwaway SurrealDB did not answer GET /version on 127.0.0.1:${PORT}." >&2
    exit 1
fi

echo "Importing the snapshot into the throwaway database..."
import_rc=0
curl_with_user root "${THROW_PASS}" \
    -H "surreal-ns: ${SURREAL_NS}" \
    -H "surreal-db: ${SURREAL_DB}" \
    -H "Accept: application/json" \
    -H "Content-Type: application/octet-stream" \
    --data-binary @"${SURQL}" \
    --max-time 600 \
    "http://127.0.0.1:${PORT}/import" >/dev/null || import_rc=$?
if [[ "${import_rc}" != 0 ]]; then
    echo "error: throwaway import failed." >&2
    exit 1
fi

INFO_JSON="${WORK}/info.json"
curl_with_user root "${THROW_PASS}" \
    -H "surreal-ns: ${SURREAL_NS}" \
    -H "surreal-db: ${SURREAL_DB}" \
    -H "Accept: application/json" \
    -H "Content-Type: text/plain" \
    --data-binary "INFO FOR DB;" \
    --max-time 120 \
    "http://127.0.0.1:${PORT}/sql" > "${INFO_JSON}"

COUNTS_TMP="${WORK}/counts"
: > "${COUNTS_TMP}"
python3 - "${INFO_JSON}" > "${WORK}/tables" <<'PY'
import json, sys
with open(sys.argv[1], "r", encoding="utf-8") as fh:
    data = json.load(fh)
if isinstance(data, list):
    if not data or not isinstance(data[0], dict):
        sys.exit("INFO FOR DB returned an empty response")
    item = data[0]
    if item.get("status", "OK") != "OK":
        sys.exit("INFO FOR DB status " + str(item.get("status")))
    data = item.get("result")
if not isinstance(data, dict) or not isinstance(data.get("tables"), dict):
    sys.exit("INFO FOR DB did not return a tables object")
for name in data["tables"]:
    print(name)
PY

while IFS= read -r table || [[ -n "${table}" ]]; do
    [[ -z "${table}" ]] && continue
    if [[ ! "${table}" =~ ^[A-Za-z_][A-Za-z0-9_]*$ ]]; then
        echo "error: refusing unexpected table name from the throwaway database." >&2
        exit 1
    fi
    COUNT_JSON="${WORK}/count.json"
    curl_with_user root "${THROW_PASS}" \
        -H "surreal-ns: ${SURREAL_NS}" \
        -H "surreal-db: ${SURREAL_DB}" \
        -H "Accept: application/json" \
        -H "Content-Type: text/plain" \
        --data-binary "SELECT count() FROM ${table} GROUP ALL;" \
        --max-time 120 \
        "http://127.0.0.1:${PORT}/sql" > "${COUNT_JSON}"
    count_value="$(sql_count "${COUNT_JSON}")"
    printf '%s\t%s\n' "${table}" "${count_value}" >> "${COUNTS_TMP}"
    rm -f "${COUNT_JSON}"
done < "${WORK}/tables"

python3 - "${MANIFEST}" "${COUNTS_TMP}" <<'PY'
import json, sys
manifest_path, counts_path = sys.argv[1:]
with open(manifest_path, "r", encoding="utf-8") as fh:
    manifest = json.load(fh)["tables"]
got = {}
with open(counts_path, "r", encoding="utf-8") as fh:
    for line in fh:
        line = line.rstrip("\n")
        if not line:
            continue
        name, raw = line.split("\t", 1)
        got[name] = int(raw)
ok = True
for name in sorted(set(manifest) | set(got)):
    if name not in manifest:
        print(f"error: row count mismatch for {name}: missing from manifest, restored {got[name]}", file=sys.stderr)
        ok = False
    elif name not in got:
        print(f"error: row count mismatch for {name}: manifest {manifest[name]}, missing after restore", file=sys.stderr)
        ok = False
    elif int(manifest[name]) != int(got[name]):
        print(f"error: row count mismatch for {name}: manifest {manifest[name]}, restored {got[name]}", file=sys.stderr)
        ok = False
if not ok:
    sys.exit(1)
print("row counts match the manifest")
PY

echo "Checking the snapshot encryption-key fingerprint..."
"${SCRIPT_DIR}/check-restore-key.sh" \
    --secrets "${SECRETS_FILE}" \
    --fingerprint "${FP_FILE}"

# The check above only proves the snapshot agrees with itself. Compare it
# to the key the running site-server actually loaded. The script prints the
# fingerprint and not the key.
SITE_FP_SH=$(cat <<'EOS'
set -eu
strip() {
  s=$1
  n=${#s}
  if [ "$n" -ge 2 ]; then
    first=$(printf '%s' "$s" | cut -c1)
    last=$(printf '%s' "$s" | cut -c"$n")
    if [ "$first" = "$last" ] && { [ "$first" = '"' ] || [ "$first" = "'" ]; }; then
      s=$(printf '%s' "$s" | cut -c2-$((n - 1)))
    fi
  fi
  printf '%s' "$s"
}
key=$(strip "${ENCRYPTION_KEY-}")
if [ -z "$key" ]; then
  echo "error: running site-server has no ENCRYPTION_KEY" >&2
  exit 1
fi
ver=$(strip "${ENCRYPTION_KEY_VERSION-}")
prev=$(strip "${ENCRYPTION_KEY_PREVIOUS-}")
# Same rule as encryption-key.sh: blank or non-numeric becomes 1, leading
# zeros collapse (01 is 1), and a value above 2^32-1 becomes 1.
case "$ver" in
  ''|*[!0-9]*) ver=1 ;;
  *)
    if [ "${#ver}" -gt 10 ]; then
      ver=1
    else
      ver=$(printf '%s' "$ver" | sed 's/^0*//')
      [ -n "$ver" ] || ver=0
      if [ "$ver" -gt 4294967295 ]; then
        ver=1
      fi
    fi
    ;;
esac
printf '%s\n%s\n%s' "$key" "$ver" "$prev" | sha256sum | awk '{print $1}'
EOS
)
live_fp="$(podman exec "${SCUFFED_SITE_CONTAINER:-scuffed-crew_site-server_1}" /bin/sh -c "${SITE_FP_SH}")"
snap_fp="$(awk 'NF && $1 !~ /^#/ { print $1; exit }' "${FP_FILE}")"
if [[ "${live_fp}" != "${snap_fp}" ]]; then
    echo "error: the running site-server encryption key does not match this snapshot." >&2
    echo "  snapshot fingerprint: ${snap_fp}" >&2
    echo "  running fingerprint:  ${live_fp}" >&2
    exit 1
fi
echo "running site-server key matches this snapshot"

if [[ "$(backup_weekday)" == "7" ]]; then
    echo "Sunday in Europe/Oslo: restic check --read-data-subset=10%."
    restic_invoke check --read-data-subset=10%
else
    echo "Skipping restic check --read-data-subset until Sunday (Europe/Oslo)."
fi

# The throwaway password must not outlive the check.
unset THROW_PASS
echo "$(date -Iseconds) Restore check complete."
hc_failed=0
ping_hc
