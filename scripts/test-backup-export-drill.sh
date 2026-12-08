#!/usr/bin/env bash
# Throwaway end-to-end check of a SurrealDB 3.2.3 HTTP export.
# Builds rows and schema (stored INSERT and TABLE DATA strings, a DEFINE
# FUNCTION and DEFINE EVENT whose bodies contain INSERT, regex literals
# /a--b/ and /^\(/, and a relation). The source also runs INSERT IGNORE,
# which 3.2.3 does not write back into the export. The drill exports with
# GET /export and counts by importing that file into a second memory server
# through scripts/lib/surreal-throwaway.sh. The count check requires the
# exact table set.
# Not run by CI. Needs docker or podman, and the image
# docker.io/surrealdb/surrealdb:v3.2.3.
# Container names include this process id and the port is chosen at start,
# so two drills on one host do not remove each other. No name matches a
# production container.
#
# v3.2.3's own /export stops mid-file when the schema has a field named
# insert or insert[*], so those two definitions are not part of this drill.

set -euo pipefail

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
SRC="scuffed-backup-drill-$$"
SRC_PORT="$(python3 -c 'import socket; s=socket.socket(); s.bind(("127.0.0.1", 0)); print(s.getsockname()[1]); s.close()')"
created=0
case "${SRC}" in
    scuffed-crew-site-server-1|scuffed-crew_site-server_1|scuffed-crew-surrealdb-1|scuffed-crew_surrealdb_1)
        echo "error: drill refuses production container name ${SRC}" >&2
        exit 1
        ;;
esac

cleanup() {
    remove_count_container || true
    if [[ "${created}" -eq 1 ]]; then
        "${RUN[@]}" rm -f "${SRC}" >/dev/null 2>&1 || true
    fi
}
trap cleanup EXIT

"${RUN[@]}" run -d --name "${SRC}" -p "127.0.0.1:${SRC_PORT}:8000" \
    "${IMAGE}" start --user root --pass "${PASS}" memory >/dev/null
created=1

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
    "${work}/counts.tsv" "scuffed-backup-count-$$"
echo "throwaway counts:"
cat "${work}/counts.tsv"
python3 -B - "${work}/counts.tsv" <<'PY'
import sys
want = {"member": 2, "team": 1, "member_of": 1, "shape": 0}
got = {}
for line in open(sys.argv[1], encoding="utf-8"):
    line = line.rstrip("\n")
    if not line:
        continue
    name, raw = line.split("\t", 1)
    got[name] = int(raw)
if got != want:
    sys.exit("error: expected exactly %s, got %s" % (want, got))
PY
echo "drill: counts match"
rm -rf "${work}"
