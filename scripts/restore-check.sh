#!/usr/bin/env bash
# Prove the latest scuffed-crew snapshot can be restored.
#
# After each backup this script:
#   1. Restores only the .surql, manifest.json, secrets.env, and
#      encryption-key.fingerprint from the latest snapshot.
#   2. Starts a throwaway SurrealDB container on the image recorded in the
#      snapshot manifest. The published port is bound to 127.0.0.1. The
#      container is not attached to the compose network, so it cannot reach
#      the live database.
#   3. Imports the .surql over HTTP POST /import.
#   4. Compares per-table row counts with the manifest.
#   5. Runs scripts/check-restore-key.sh, then compares that fingerprint with
#      the key loaded in the running site-server container.
#   6. On Sundays (Europe/Oslo) runs `restic check --read-data-subset=10%`.
#
# The temp directory and the throwaway container are removed by the EXIT
# trap, including on failure. SIGKILL skips that trap. The next run removes
# leftover containers labeled scuffed.backup.throwaway=1, and a failed rm
# fails the run. Nothing here writes to the live database. The live
# containers are never stopped, removed, or imported into.
#
# Reads /etc/scuffed-crew/backup.env when RESTIC_* and SFTP_COMMAND are unset.
# SFTP_COMMAND, when set, is passed to every restic call.
#   HEALTHCHECKS_RESTORE_URL   Optional ping URL (no trailing slash). Unset or empty skips every ping.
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
# shellcheck source=lib/surreal-throwaway.sh
source "${SCRIPT_DIR}/lib/surreal-throwaway.sh"

umask 077

# The ping URL goes to curl's config on stdin, not argv. No URL, no ping.
ping_hc() {
    local suffix="${1:-}"
    local url esc
    [[ -n "${HEALTHCHECKS_RESTORE_URL:-}" ]] || return 0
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

WORK=""
hc_failed=0

cleanup() {
    local rc=$?
    remove_count_container || true
    if [[ -n "${WORK}" ]]; then
        rm -rf "${WORK}"
    fi
    if [[ "${hc_failed}" == 1 ]]; then
        ping_hc /fail
    fi
    exit "${rc}"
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
    echo "restore-check: HEALTHCHECKS_RESTORE_URL is unset or empty, monitoring pings are disabled." >&2
    trap cleanup EXIT
elif [[ "${armed}" -ne 1 ]]; then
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
if ! sweep_throwaway_containers; then
    exit 1
fi
echo "$(date -Iseconds) Starting restore check..."

WORK="$(mktemp -d)"
chmod 700 "${WORK}"
RESTORE_DIR="${WORK}/restore"
mkdir -p "${RESTORE_DIR}"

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

manifest_env="$(python3 -B - "${MANIFEST}" <<'PY'
import json, shlex, sys
with open(sys.argv[1], "r", encoding="utf-8") as fh:
    doc = json.load(fh)
image = doc.get("surrealdb_image") or ""
ns = doc.get("namespace") or ""
db = doc.get("database") or ""
tables = doc.get("tables")
sha = doc.get("export_sha256")
if not image or not ns or not db or not isinstance(tables, dict):
    sys.exit("manifest is missing image, namespace, database, or tables")
if not tables:
    sys.exit("manifest has no tables")
if not isinstance(sha, str) or len(sha) != 64 or any(c not in "0123456789abcdef" for c in sha):
    sys.exit("manifest is missing export_sha256")
if not all(isinstance(k, str) and k.isidentifier() and isinstance(v, int) and not isinstance(v, bool) and v >= 0 for k, v in tables.items()):
    sys.exit("manifest tables are not a map of names to counts")
print("SURREAL_IMAGE=" + shlex.quote(image))
print("SURREAL_NS=" + shlex.quote(ns))
print("SURREAL_DB=" + shlex.quote(db))
print("EXPORT_SHA=" + shlex.quote(sha))
PY
)" || exit 1
eval "${manifest_env}"

if ! export_sections_paired "${SURQL}"; then
    exit 1
fi
actual_sha="$(sha256sum "${SURQL}" | awk '{print $1}')"
if [[ "${actual_sha}" != "${EXPORT_SHA}" ]]; then
    echo "error: export sha256 does not match the manifest." >&2
    exit 1
fi

echo "Throwaway SurrealDB ${SURREAL_IMAGE} on 127.0.0.1 (memory, not the compose network)..."
COUNTS_TMP="${WORK}/counts.tsv"
if ! surreal_throwaway_counts "${SURREAL_IMAGE}" "${SURQL}" "${SURREAL_NS}" "${SURREAL_DB}" "${COUNTS_TMP}" "scuffed-restore-check-$$"; then
    echo "error: throwaway import failed." >&2
    exit 1
fi

python3 -B - "${MANIFEST}" "${COUNTS_TMP}" <<'PY'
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

echo "$(date -Iseconds) Restore check complete."
hc_failed=0
ping_hc
