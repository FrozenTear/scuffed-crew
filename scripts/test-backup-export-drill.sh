#!/usr/bin/env bash
# Throwaway end-to-end check of a SurrealDB 3.2.3 HTTP export.
# Creates a few rows, including a relation and strings that contain brackets
# and quotes, exports with GET /export, counts with scripts/lib/surql-counts.py,
# imports that file into a second empty server, and compares SELECT count().
# Not run by CI. Needs docker or podman, and the image
# docker.io/surrealdb/surrealdb:v3.2.3.

set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
if command -v podman >/dev/null 2>&1; then
    RUN=(podman)
elif command -v docker >/dev/null 2>&1; then
    RUN=(sudo docker)
else
    echo "error: podman or docker is required" >&2
    exit 1
fi

IMAGE=docker.io/surrealdb/surrealdb:v3.2.3
PASS=fixture-pass
SRC=scuffed-export-drill-src
DST=scuffed-export-drill-dst
SRC_PORT=18011
DST_PORT=18012

GUARD_HYPHEN=scuffed-crew-site-server-1
GUARD_UNDER=scuffed-crew_site-server_1
ERR_DB=scuffed-import-err
MISMATCH_DB=scuffed-import-mismatch
cleanup() {
    "${RUN[@]}" rm -f "${SRC}" "${DST}" "${GUARD_HYPHEN}" "${GUARD_UNDER}" "${ERR_DB}" "${MISMATCH_DB}" >/dev/null 2>&1 || true
}
trap cleanup EXIT

"${RUN[@]}" rm -f "${SRC}" "${DST}" >/dev/null 2>&1 || true
"${RUN[@]}" run -d --name "${SRC}" -p "127.0.0.1:${SRC_PORT}:8000" \
    "${IMAGE}" start --user root --pass "${PASS}" memory >/dev/null
"${RUN[@]}" run -d --name "${DST}" -p "127.0.0.1:${DST_PORT}:8000" \
    "${IMAGE}" start --user root --pass "${PASS}" memory >/dev/null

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
wait_ready "${SRC_PORT}"
wait_ready "${DST_PORT}"

auth() { printf 'user = "root:%s"\n' "${PASS}"; }
sql() {
    local port="$1"
    local query="$2"
    auth | curl -sS -f -K - \
        -H 'surreal-ns: scuffed_crew' -H 'surreal-db: main' \
        -H 'Accept: application/json' -H 'Content-Type: text/plain' \
        --data-binary "${query}" \
        "http://127.0.0.1:${port}/sql" >/dev/null
}

sql "${SRC_PORT}" 'DEFINE NAMESPACE IF NOT EXISTS scuffed_crew; DEFINE DATABASE IF NOT EXISTS main;'
sql "${SRC_PORT}" 'DEFINE TABLE member SCHEMALESS; DEFINE TABLE team SCHEMALESS; DEFINE TABLE member_of TYPE RELATION IN member OUT team SCHEMALESS;'
sql "${SRC_PORT}" 'INSERT INTO member [ { id: member:1, note: "try INSERT [ 1, 2, 3 ] here", extra: "try INSERT [ 1, 2, 3 ] here", sneak: "see -- TABLE DATA: ghost", broken: "see INSERT [" }, { id: member:2, quote: "say \"hi\"" } ];'
sql "${SRC_PORT}" 'INSERT INTO team { id: team:1, name: "crew" };'
sql "${SRC_PORT}" 'RELATE member:1->member_of->team:1 SET since = "2026";'

work="$(mktemp -d)"
auth | curl -sS -f -K - \
    -H 'surreal-ns: scuffed_crew' -H 'surreal-db: main' \
    -H 'Accept: text/plain' \
    -o "${work}/export.surql" \
    "http://127.0.0.1:${SRC_PORT}/export"
echo "export bytes: $(wc -c < "${work}/export.surql" | tr -d '[:space:]')"
grep -n 'TABLE DATA' "${work}/export.surql"
python3 "${SCRIPT_DIR}/lib/surql-counts.py" "${work}/export.surql" | tee "${work}/manifest-tables.json"

# Empty destination. No site-server, so nothing seeds bootstrap_lock.
# The export is one database. The namespace and database have to exist first
# or every statement in the file answers NotFound.
sql "${DST_PORT}" 'DEFINE NAMESPACE IF NOT EXISTS scuffed_crew; DEFINE DATABASE IF NOT EXISTS main;'
import_body="$(auth | curl -sS -f -K - \
    -H 'surreal-ns: scuffed_crew' -H 'surreal-db: main' \
    -H 'Accept: application/json' -H 'Content-Type: application/octet-stream' \
    --data-binary @"${work}/export.surql" \
    "http://127.0.0.1:${DST_PORT}/import")"
if printf '%s' "${import_body}" | grep -q '"status":"ERR"'; then
    echo "error: import reported a statement error" >&2
    printf '%s\n' "${import_body}" >&2
    exit 1
fi

python3 - "${work}/manifest-tables.json" "${DST_PORT}" "${PASS}" <<'PY'
import json, subprocess, sys
manifest = json.load(open(sys.argv[1], encoding="utf-8"))
port, password = sys.argv[2], sys.argv[3]
cfg = f'user = "root:{password}"\n'
for table, expected in sorted(manifest.items()):
    query = f"SELECT count() FROM {table} GROUP ALL;"
    proc = subprocess.run(
        ["curl", "-sS", "-f", "-K", "-",
         "-H", "surreal-ns: scuffed_crew", "-H", "surreal-db: main",
         "-H", "Accept: application/json", "-H", "Content-Type: text/plain",
         "--data-binary", query, f"http://127.0.0.1:{port}/sql"],
        input=cfg, text=True, check=True, capture_output=True,
    )
    body = json.loads(proc.stdout)
    result = body[0]["result"]
    if isinstance(result, str):
        sys.exit(f"{table}: {result}")
    got = result[0]["count"]
    print(f"{table}: manifest {expected}, restored {got}")
    if int(got) != int(expected):
        sys.exit(f"mismatch for {table}")
print("drill: counts match")
PY

# --import against the same live server. The password stays in the secrets
# file and on curl's stdin. These three calls must not report success.
secrets="${work}/secrets.env"
cat > "${secrets}" <<'EOF'
SURREALDB_USER=root
SURREALDB_PASSWORD=fixture-pass
SURREALDB_NS=scuffed_crew
SURREALDB_DB=main
EOF
chmod 600 "${secrets}"
python3 - "${work}/manifest-tables.json" "${work}/manifest.json" <<'PY'
import json, sys
tables = json.load(open(sys.argv[1], encoding="utf-8"))
json.dump({"tables": tables}, open(sys.argv[2], "w", encoding="utf-8"))
PY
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

echo "== --import refuses a database that already has tables =="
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
printf '%s\n' '{"tables":{"member":1}}' > "${work}/err-manifest.json"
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
python3 - "${work}/manifest.json" "${work}/bad-manifest.json" <<'PY'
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
if grep -q 'fixture-pass' "${work}/guard-hyphen.out" "${work}/nonempty.out" "${work}/err.out" "${work}/mismatch.out"; then
    echo "error: the database password was printed" >&2
    exit 1
fi
rm -rf "${work}"
