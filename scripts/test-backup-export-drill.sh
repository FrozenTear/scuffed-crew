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

cleanup() {
    "${RUN[@]}" rm -f "${SRC}" "${DST}" >/dev/null 2>&1 || true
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
rm -rf "${work}"
