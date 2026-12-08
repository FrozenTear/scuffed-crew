#!/usr/bin/env bash
# Throwaway end-to-end check of a SurrealDB 3.2.3 HTTP export.
# Builds rows and schema that have broken text counters (stored INSERT and
# TABLE DATA strings, a DEFINE FUNCTION and DEFINE EVENT whose bodies contain
# INSERT, regex literals /a--b/ and /^\(/, INSERT IGNORE, and a relation),
# exports with GET /export, and counts by importing that file into a second
# memory server through scripts/lib/surreal-throwaway.sh.
# Not run by CI. Needs rootful podman or docker, because --import-file reads the
# container IP, and the image docker.io/surrealdb/surrealdb:v3.2.3.
#
# v3.2.3's own /export stops mid-file when the schema has a field named
# insert or insert[*], so those two definitions are not part of this drill.

set -euo pipefail

# Never touch production volumes. The default inside this drill is its own
# prefix. An explicit production prefix is refused before any container runs.
prefix="${SCUFFED_RESTORE_VOLUME_PREFIX:-scuffed-drill_}"
case "${prefix}" in
    scuffed-crew_|scuffed-crew)
        echo "error: drill refuses the production volume prefix ${prefix}" >&2
        exit 1
        ;;
esac
export SCUFFED_RESTORE_VOLUME_PREFIX="${prefix}"

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
# shellcheck source=lib/surreal-throwaway.sh
source "${SCRIPT_DIR}/lib/surreal-throwaway.sh"

if command -v podman >/dev/null 2>&1; then
    RUN=(podman)
else
    command -v docker >/dev/null 2>&1 || { echo "error: podman or docker is required" >&2; exit 1; }
    RUN=(sudo docker)
    export SCUFFED_CONTAINER_CLI="sudo docker"
fi

IMAGE=docker.io/surrealdb/surrealdb:v3.2.3
PASS=fixture-pass
SRC=scuffed-export-drill-src
SRC_PORT=18011
DST=scuffed-export-drill-dst
DST_PORT=18012
GUARD_HYPHEN=scuffed-drill-site-server-1
GUARD_UNDER=scuffed-drill_site-server_1
ERR_DB=scuffed-import-err
MISMATCH_DB=scuffed-import-mismatch
OK_DB=scuffed-import-ok
work=""

cleanup() {
    remove_count_container || true
    "${RUN[@]}" rm -f "${SRC}" "${DST}" "${GUARD_HYPHEN}" "${GUARD_UNDER}" "${ERR_DB}" "${MISMATCH_DB}" "${OK_DB}" >/dev/null 2>&1 || true
    "${RUN[@]}" volume rm -f scuffed-drill_uploads-data scuffed-drill_reports-data >/dev/null 2>&1 || true
    if [[ -n "${work}" ]]; then
        rm -rf "${work}"
    fi
}
trap cleanup EXIT

"${RUN[@]}" rm -f "${SRC}" >/dev/null 2>&1 || true
"${RUN[@]}" run -d --name "${SRC}" -p "127.0.0.1:${SRC_PORT}:8000" \
    "${IMAGE}" start --user root --pass "${PASS}" memory >/dev/null

for _ in $(seq 1 40); do
    if curl -fsS --max-time 2 "http://127.0.0.1:${SRC_PORT}/version" >/dev/null 2>&1; then
        break
    fi
    sleep 0.5
done
curl -fsS --max-time 2 "http://127.0.0.1:${SRC_PORT}/version" >/dev/null

python3 -B - "${SRC_PORT}" "${PASS}" <<'PY'
import json, subprocess, sys
port, password = sys.argv[1], sys.argv[2]
auth = f'user = "root:{password}"\n'
statements = [
    "DEFINE NAMESPACE IF NOT EXISTS scuffed_crew;",
    "DEFINE DATABASE IF NOT EXISTS main;",
    "DEFINE TABLE member SCHEMALESS;",
    "DEFINE TABLE team SCHEMALESS;",
    "DEFINE TABLE member_of TYPE RELATION IN member OUT team SCHEMALESS;",
    "DEFINE TABLE shape SCHEMALESS;",
    "DEFINE FIELD note ON shape TYPE string ASSERT $value = /a--b/ OR true;",
    r"DEFINE FIELD code ON shape TYPE string ASSERT $value = /^\(/ OR true;",
    "DEFINE FUNCTION fn::seed() { INSERT [{ id: member:90 }, { id: member:91 }]; };",
    "DEFINE EVENT ev ON team WHEN false THEN { INSERT [{ id: team:8 }, { id: team:9 }]; };",
    "INSERT INTO member [ { id: member:1, note: 'try INSERT [ 1, 2, 3 ] here', sneak: 'see -- TABLE DATA: ghost' }, { id: member:2, quote: 'say \"hi\"' } ];",
    "INSERT IGNORE INTO member [ { id: member:1, note: 'dup' } ];",
    "INSERT INTO team { id: team:1, name: 'crew' };",
    "RELATE member:1->member_of->team:1 SET since = '2026';",
]
for query in statements:
    proc = subprocess.run(
        ["curl", "-sS", "-f", "-K", "-",
         "-H", "surreal-ns: scuffed_crew", "-H", "surreal-db: main",
         "-H", "Accept: application/json", "-H", "Content-Type: text/plain",
         "--data-binary", query, f"http://127.0.0.1:{port}/sql"],
        input=auth, text=True, check=True, capture_output=True,
    )
    body = json.loads(proc.stdout)
    if not isinstance(body, list) or any(item.get("status") != "OK" for item in body):
        sys.exit(query[:80] + "\n" + proc.stdout[:400])
print("drill: source rows created")
PY

work="$(mktemp -d)"
printf 'user = "root:%s"\n' "${PASS}" | curl -sS -f -K - \
    -H 'surreal-ns: scuffed_crew' -H 'surreal-db: main' \
    -H 'Accept: text/plain' \
    -o "${work}/export.surql" \
    "http://127.0.0.1:${SRC_PORT}/export"
echo "export bytes: $(wc -c < "${work}/export.surql" | tr -d '[:space:]')"
grep -q 'try INSERT \[ 1, 2, 3 \] here' "${work}/export.surql" || { echo "error: export missed the stored INSERT string" >&2; exit 1; }
grep -q 'see -- TABLE DATA:' "${work}/export.surql" || { echo "error: export missed the stored TABLE DATA string" >&2; exit 1; }
grep -q 'fn::seed' "${work}/export.surql" || { echo "error: export missed the function" >&2; exit 1; }
grep -q 'DEFINE EVENT' "${work}/export.surql" || { echo "error: export missed the event" >&2; exit 1; }
grep -q '/a--b/' "${work}/export.surql" || { echo "error: export missed /a--b/" >&2; exit 1; }
grep -F -q '/^\(' "${work}/export.surql" || { echo "error: export missed the caret regex" >&2; exit 1; }
grep -q 'INSERT RELATION' "${work}/export.surql" || { echo "error: export missed the relation" >&2; exit 1; }
grep -q 'INSERT \[' "${work}/export.surql" || { echo "error: export missed the member INSERT" >&2; exit 1; }

surreal_throwaway_counts "${IMAGE}" "${work}/export.surql" scuffed_crew main \
    "${work}/counts.tsv" "scuffed-backup-count-drill"
echo "throwaway counts:"
cat "${work}/counts.tsv"
awk -F '\t' '
$1=="member" { m=$2 }
$1=="team" { t=$2 }
$1=="member_of" { r=$2 }
$1=="shape" { s=$2 }
END {
  if (m+0 != 2 || t+0 != 1 || r+0 != 1 || s+0 != 0) {
    printf "error: expected member 2, team 1, member_of 1, shape 0\n" > "/dev/stderr"
    exit 1
  }
}
' "${work}/counts.tsv"
echo "drill: counts match"

python3 -B - "${work}/counts.tsv" "${work}/export.surql" "${work}/manifest.json" <<'PY'
import hashlib, json, sys
counts = {}
for line in open(sys.argv[1], encoding="utf-8"):
    line = line.rstrip("\n")
    if not line:
        continue
    name, raw = line.split("\t", 1)
    counts[name] = int(raw)
digest = hashlib.sha256(open(sys.argv[2], "rb").read()).hexdigest()
json.dump({
    "namespace": "scuffed_crew",
    "database": "main",
    "export_sha256": digest,
    "tables": counts,
}, open(sys.argv[3], "w", encoding="utf-8"))
PY
secrets="${work}/secrets.env"
cat > "${secrets}" <<'EOF'
SURREALDB_USER=root
SURREALDB_PASSWORD=fixture-pass
SURREALDB_NS=scuffed_crew
SURREALDB_DB=main
EOF
chmod 600 "${secrets}"
wait_ready() {
    local port="$1"
    for _ in $(seq 1 40); do
        if curl -fsS --max-time 2 "http://127.0.0.1:${port}/version" >/dev/null 2>&1; then
            return 0
        fi
        sleep 0.5
    done
    echo "error: surreal on ${port} did not answer /version" >&2
    return 1
}
"${RUN[@]}" run -d --name "${DST}" -p "127.0.0.1:${DST_PORT}:8000" \
    "${IMAGE}" start --user root --pass "${PASS}" memory >/dev/null
wait_ready "${DST_PORT}"
printf 'user = "root:%s"\n' "${PASS}" | curl -sS -f -K - \
    -H 'surreal-ns: scuffed_crew' -H 'surreal-db: main' \
    -H 'Accept: application/json' -H 'Content-Type: text/plain' \
    --data-binary 'DEFINE NAMESPACE IF NOT EXISTS scuffed_crew; DEFINE DATABASE IF NOT EXISTS main;' \
    "http://127.0.0.1:${DST_PORT}/sql" >/dev/null
printf 'user = "root:%s"\n' "${PASS}" | curl -sS -f -K - \
    -H 'surreal-ns: scuffed_crew' -H 'surreal-db: main' \
    -H 'Accept: application/json' -H 'Content-Type: application/octet-stream' \
    --data-binary @"${work}/export.surql" \
    "http://127.0.0.1:${DST_PORT}/import" >/dev/null

run_import() {
    local db="$1"
    local file="$2"
    local manifest="$3"
    local out="$4"
    set +e
    SCUFFED_CONTAINER_CLI="${RUN[*]}" \
        SCUFFED_DB_CONTAINER="${db}" \
        SCUFFED_SECRETS_FILE="${secrets}" \
        SCUFFED_MANIFEST="${manifest}" \
        "${SCRIPT_DIR}/restore.sh" --import-file "${file}" >"${out}" 2>&1
    local rc=$?
    set -e
    printf '%s\n' "${rc}"
}

echo "== site-server guard matches both container names =="
"${RUN[@]}" run -d --name "${GUARD_HYPHEN}" "${IMAGE}" start --user root --pass "${PASS}" memory >/dev/null
hyphen_rc="$(run_import "${DST}" "${work}/export.surql" "${work}/manifest.json" "${work}/guard-hyphen.out")"
grep -q 'site-server is running' "${work}/guard-hyphen.out" || {
    echo "error: hyphen site-server name was not refused" >&2
    cat "${work}/guard-hyphen.out" >&2
    exit 1
}
[[ "${hyphen_rc}" -ne 0 ]] || { echo "error: hyphen guard exited 0" >&2; exit 1; }
"${RUN[@]}" rm -f "${GUARD_HYPHEN}" >/dev/null
"${RUN[@]}" run -d --name "${GUARD_UNDER}" "${IMAGE}" start --user root --pass "${PASS}" memory >/dev/null
under_rc="$(run_import "${DST}" "${work}/export.surql" "${work}/manifest.json" "${work}/guard-under.out")"
grep -q 'site-server is running' "${work}/guard-under.out" || {
    echo "error: underscore site-server name was not refused" >&2
    cat "${work}/guard-under.out" >&2
    exit 1
}
[[ "${under_rc}" -ne 0 ]] || { echo "error: underscore guard exited 0" >&2; exit 1; }
"${RUN[@]}" rm -f "${GUARD_UNDER}" >/dev/null
echo "drill: both site-server names refused"

echo "== --import-file refuses a database that already has tables =="
nonempty_rc="$(run_import "${DST}" "${work}/export.surql" "${work}/manifest.json" "${work}/nonempty.out")"
grep -q 'refusing to import' "${work}/nonempty.out" || {
    echo "error: non-empty target was not refused" >&2
    cat "${work}/nonempty.out" >&2
    exit 1
}
[[ "${nonempty_rc}" -ne 0 ]] || { echo "error: non-empty import exited 0" >&2; exit 1; }
grep -q 'Import complete' "${work}/nonempty.out" && { echo "error: non-empty import reported success" >&2; exit 1; }
echo "drill: non-empty target refused"

echo "== an ERR in the import response fails =="
"${RUN[@]}" run -d --name "${ERR_DB}" -p "127.0.0.1:18013:8000" \
    "${IMAGE}" start --user root --pass "${PASS}" memory >/dev/null
wait_ready 18013
printf '%s\n' 'OPTION IMPORT;' 'THROW "drill";' > "${work}/err.surql"
python3 -B - "${work}/err.surql" "${work}/err-manifest.json" <<'PY'
import hashlib, json, sys
digest = hashlib.sha256(open(sys.argv[1], "rb").read()).hexdigest()
json.dump({
    "namespace": "scuffed_crew",
    "database": "main",
    "export_sha256": digest,
    "tables": {"member": 1},
}, open(sys.argv[2], "w", encoding="utf-8"))
PY
err_rc="$(run_import "${ERR_DB}" "${work}/err.surql" "${work}/err-manifest.json" "${work}/err.out")"
grep -q 'import statement failed' "${work}/err.out" || {
    echo "error: ERR import was accepted" >&2
    cat "${work}/err.out" >&2
    exit 1
}
[[ "${err_rc}" -ne 0 ]] || { echo "error: ERR import exited 0" >&2; exit 1; }
grep -q 'Import complete' "${work}/err.out" && { echo "error: ERR import reported success" >&2; exit 1; }
echo "drill: ERR fails the import"

echo "== a count mismatch fails =="
"${RUN[@]}" run -d --name "${MISMATCH_DB}" -p "127.0.0.1:18014:8000" \
    "${IMAGE}" start --user root --pass "${PASS}" memory >/dev/null
wait_ready 18014
python3 -B - "${work}/manifest.json" "${work}/bad-manifest.json" <<'PY'
import json, sys
doc = json.load(open(sys.argv[1], encoding="utf-8"))
doc["tables"]["member"] = 99
json.dump(doc, open(sys.argv[2], "w", encoding="utf-8"))
PY
bad_rc="$(run_import "${MISMATCH_DB}" "${work}/export.surql" "${work}/bad-manifest.json" "${work}/mismatch.out")"
grep -q 'manifest says 99' "${work}/mismatch.out" || {
    echo "error: count mismatch was accepted" >&2
    cat "${work}/mismatch.out" >&2
    exit 1
}
[[ "${bad_rc}" -ne 0 ]] || { echo "error: mismatch import exited 0" >&2; exit 1; }
grep -q 'Import complete' "${work}/mismatch.out" && { echo "error: mismatch import reported success" >&2; exit 1; }
echo "drill: count mismatch fails"
echo "== --import-file into an empty database succeeds =="
"${RUN[@]}" run -d --name "${OK_DB}" -p "127.0.0.1:18015:8000" \
    "${IMAGE}" start --user root --pass "${PASS}" memory >/dev/null
wait_ready 18015
ok_rc="$(run_import "${OK_DB}" "${work}/export.surql" "${work}/manifest.json" "${work}/ok.out")"
[[ "${ok_rc}" -eq 0 ]] || { echo "error: empty import failed: $(cat "${work}/ok.out")" >&2; exit 1; }
grep -q 'Import complete' "${work}/ok.out" || { echo "error: empty import did not report success" >&2; exit 1; }
echo "drill: empty import succeeded"

echo "== --copy-volumes copies the prefixed volume trees =="
volroot="${work}/volumes"
mkdir -p "${volroot}/somewhere/scuffed-drill_uploads-data/_data" \
    "${volroot}/somewhere/scuffed-drill_reports-data/_data"
printf 'upload\n' > "${volroot}/somewhere/scuffed-drill_uploads-data/_data/keep"
printf 'report\n' > "${volroot}/somewhere/scuffed-drill_reports-data/_data/keep"
SCUFFED_RESTORE_DIR="${volroot}" SCUFFED_CONTAINER_CLI="${RUN[*]}" \
    "${SCRIPT_DIR}/restore.sh" --copy-volumes
up_dest="$("${RUN[@]}" volume inspect scuffed-drill_uploads-data --format '{{.Mountpoint}}')"
rep_dest="$("${RUN[@]}" volume inspect scuffed-drill_reports-data --format '{{.Mountpoint}}')"
read_vol() {
    if [[ "${RUN[0]}" == "sudo" ]]; then
        sudo cat "$1"
    else
        cat "$1"
    fi
}
read_vol "${up_dest}/keep" | grep -q 'upload' || { echo "error: uploads-data was not copied" >&2; exit 1; }
read_vol "${rep_dest}/keep" | grep -q 'report' || { echo "error: reports-data was not copied" >&2; exit 1; }
echo "drill: volumes copied"

if grep -q 'fixture-pass' "${work}/guard-hyphen.out" "${work}/guard-under.out" "${work}/nonempty.out" "${work}/err.out" "${work}/mismatch.out" "${work}/ok.out"; then
    echo "error: the database password was printed" >&2
    exit 1
fi
rm -rf "${work}"
work=""
