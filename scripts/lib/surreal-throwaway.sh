#!/usr/bin/env bash
# Start a throwaway SurrealDB, import one .surql, and write per-table counts.
# Only the published port is bound to 127.0.0.1. Inside the container,
# SurrealDB listens on 0.0.0.0:8000 on the default network. The throwaway
# password is what keeps that port from being an open database. Storage is
# memory. Podman applies --memory and --memory-swap from
# SCUFFED_THROWAWAY_MEMORY (default 2g). The two values are equal, so the
# container has no swap and is killed when it hits the cap. The container
# is not attached to a compose network. Credentials travel to curl on stdin.
#
# The caller's EXIT trap should call remove_count_container. That trap does
# not run on SIGKILL. surreal_throwaway_counts removes the container when the
# import and the counts finish, and it first removes leftover containers that
# carry the label scuffed.backup.throwaway=1. An rm failure is printed and
# fails the run.
#
# surreal_throwaway_counts IMAGE SURQL NS DB COUNTS_OUT CONTAINER_NAME
# COUNTS_OUT is name<TAB>count lines. Table names that are not identifiers
# fail the run. HTTP errors and any statement status other than OK fail.
# A successful /import may answer [] on SurrealDB 3.2.3 and on SurrealDB 4.
# That empty list is accepted only for the import step. Callers still reject
# a truncated export by pairing every "-- TABLE:" line with
# "-- TABLE DATA:", by reading the database log, and by refusing a manifest
# with no tables.

COUNT_CONTAINER_NAME=""
COUNT_WORK=""

container_cli() {
    if [[ -n "${SCUFFED_CONTAINER_CLI:-}" ]]; then
        # shellcheck disable=SC2086
        ${SCUFFED_CONTAINER_CLI} "$@"
    else
        podman "$@"
    fi
}

remove_count_container() {
    local name
    [[ -n "${COUNT_CONTAINER_NAME}" ]] || return 0
    case "${COUNT_CONTAINER_NAME}" in
        scuffed-backup-count-*|scuffed-restore-check-*) ;;
        *)
            echo "error: refusing to remove unexpected container ${COUNT_CONTAINER_NAME}" >&2
            return 1
            ;;
    esac
    name="${COUNT_CONTAINER_NAME}"
    if ! container_cli rm -f "${name}" >/dev/null; then
        echo "error: could not remove throwaway container ${name}" >&2
        return 1
    fi
    COUNT_CONTAINER_NAME=""
    if [[ -n "${COUNT_WORK}" ]]; then
        rm -rf "${COUNT_WORK}" || return 1
        COUNT_WORK=""
    fi
}

# Leftovers from a SIGKILL. Only containers this helper labeled.
sweep_throwaway_containers() {
    local id ids rc
    rc=0
    ids="$(container_cli ps -aq --filter label=scuffed.backup.throwaway=1)" || rc=$?
    if [[ "${rc}" -ne 0 ]]; then
        echo "error: could not list throwaway containers." >&2
        return 1
    fi
    while IFS= read -r id; do
        [[ -n "${id}" ]] || continue
        if ! container_cli rm -f "${id}" >/dev/null; then
            echo "error: could not remove leftover throwaway ${id}" >&2
            return 1
        fi
    done <<< "${ids}"
}

# Exit 0 only when every statement status is OK. A successful /import may
# answer [] on SurrealDB 3.2.3 and on SurrealDB 4, so an empty list is OK
# for the import only. An error object, a non-JSON body, or any status
# other than OK fails.
require_statements_ok() {
    local file="$1"
    local http="$2"
    local label="$3"
    if [[ "${http}" != 2* ]]; then
        echo "error: ${label} failed (HTTP ${http})." >&2
        cat "${file}" >&2
        return 1
    fi
    python3 -B - "${file}" "${label}" <<'PY'
import json, sys
path, label = sys.argv[1], sys.argv[2]
raw = open(path, encoding="utf-8").read()
if not raw.strip():
    sys.exit(label + " response was empty")
try:
    body = json.loads(raw)
except json.JSONDecodeError:
    sys.exit(label + " response was not JSON")
if isinstance(body, dict):
    detail = body.get("information") or body.get("description") or body
    sys.exit(label + " failed: " + str(detail))
if not isinstance(body, list):
    sys.exit(label + " response was not a list of statements")
if label != "throwaway import" and not body:
    sys.exit(label + " response was not a list of statements")
for item in body:
    if not isinstance(item, dict) or item.get("status") != "OK":
        detail = item.get("result") if isinstance(item, dict) else item
        sys.exit(label + " statement failed: " + str(detail))
PY
}

# Every line-anchored "-- TABLE: name" needs a "-- TABLE DATA: name".
# SurrealDB 3.2.3 writes that header even for an empty table. A failed
# export task stops mid-file and leaves a TABLE line with no DATA line.
export_sections_paired() {
    python3 -B - "$1" <<'PY'
import sys
path = sys.argv[1]
tables = []
data = set()
with open(path, encoding="utf-8", errors="replace") as fh:
    for line in fh:
        line = line.rstrip("\n")
        if line.startswith("-- TABLE DATA: "):
            data.add(line[len("-- TABLE DATA: "):].strip())
        elif line.startswith("-- TABLE: "):
            tables.append(line[len("-- TABLE: "):].strip())
missing = [name for name in tables if name not in data]
if missing:
    sys.exit("export is missing TABLE DATA for: " + ", ".join(missing))
PY
}

# SCUFFED_THROWAWAY_MEMORY is a podman --memory size. Default 2g.
# --memory-swap is set to the same value, so the throwaway cannot swap.
# Documented in docs/deploy.md under Backups.
throwaway_memory_limit() {
    local cap="${SCUFFED_THROWAWAY_MEMORY:-2g}"
    if [[ ! "${cap}" =~ ^[1-9][0-9]*([bB]|[kKmMgGtTpP][iI]?[bB]?)?$ ]]; then
        echo "error: SCUFFED_THROWAWAY_MEMORY must be a podman memory size such as 2g or 512m." >&2
        return 1
    fi
    printf '%s\n' "${cap}"
}

# Return 0 after printing when the throwaway container was OOM-killed.
throwaway_report_memory_cap() {
    local cap="$1"
    local oom=""
    [[ -n "${COUNT_CONTAINER_NAME}" ]] || return 1
    oom="$(container_cli inspect "${COUNT_CONTAINER_NAME}" --format '{{.State.OOMKilled}}' 2>/dev/null || true)"
    if [[ "${oom}" == "true" ]]; then
        echo "error: throwaway SurrealDB hit its memory cap (${cap}). Raise SCUFFED_THROWAWAY_MEMORY (for example SCUFFED_THROWAWAY_MEMORY=4g) and run again. This script sets --memory-swap equal to --memory, so the container has no swap." >&2
        return 0
    fi
    return 1
}

surreal_throwaway_counts() {
    local image="$1"
    local surql="$2"
    local ns="$3"
    local db="$4"
    local counts_out="$5"
    local name="$6"
    local work pass env_file port http ready table count_value mem
    sweep_throwaway_containers || return 1
    if [[ ! "${ns}" =~ ^[A-Za-z_][A-Za-z0-9_]*$ || ! "${db}" =~ ^[A-Za-z_][A-Za-z0-9_]*$ ]]; then
        echo "error: namespace or database is not an identifier." >&2
        return 1
    fi
    if [[ ! -s "${surql}" ]]; then
        echo "error: export file is missing or empty." >&2
        return 1
    fi
    case "${name}" in
        scuffed-backup-count-*|scuffed-restore-check-*) ;;
        *)
            echo "error: refusing throwaway name ${name}." >&2
            return 1
            ;;
    esac
    mem="$(throwaway_memory_limit)" || return 1
    work="$(mktemp -d)" || return 1
    chmod 700 "${work}" || return 1
    COUNT_WORK="${work}"
    COUNT_CONTAINER_NAME="${name}"
    pass="$(od -An -tx1 -N 18 /dev/urandom | tr -d ' \n')" || return 1
    env_file="${work}/throwaway.env"
    printf 'SURREAL_USER=root\nSURREAL_PASS=%s\n' "${pass}" > "${env_file}" || return 1
    chmod 600 "${env_file}" || return 1
    # Default network only. Do not pass the compose network. Do not run as
    # host root: memory storage needs no writable volume. --memory-swap
    # equals --memory so the throwaway cannot swap. The published port
    # stays on 127.0.0.1.
    if ! container_cli run -d \
        --name "${name}" \
        --pull=never \
        --cap-drop=all \
        --security-opt=no-new-privileges \
        --memory "${mem}" \
        --memory-swap "${mem}" \
        --label scuffed.backup.throwaway=1 \
        -p "127.0.0.1::8000" \
        --env-file "${env_file}" \
        "${image}" \
        start memory >/dev/null
    then
        throwaway_report_memory_cap "${mem}" || echo "error: could not start the throwaway SurrealDB." >&2
        return 1
    fi
    if ! port="$(container_cli inspect "${name}" --format '{{(index (index .NetworkSettings.Ports "8000/tcp") 0).HostPort}}')"; then
        throwaway_report_memory_cap "${mem}" || true
        return 1
    fi
    if [[ -z "${port}" || ! "${port}" =~ ^[0-9]+$ ]]; then
        throwaway_report_memory_cap "${mem}" || echo "error: throwaway container has no localhost port." >&2
        return 1
    fi
    ready=0
    for _ in $(seq 1 60); do
        if curl -sS -f --max-time 2 "http://127.0.0.1:${port}/version" >/dev/null 2>&1; then
            ready=1
            break
        fi
        if throwaway_report_memory_cap "${mem}"; then
            return 1
        fi
        sleep 1
    done
    if [[ "${ready}" != 1 ]]; then
        echo "error: throwaway SurrealDB did not answer GET /version on 127.0.0.1:${port}." >&2
        return 1
    fi
    if ! http="$(printf 'user = "root:%s"\n' "${pass}" | curl -sS -K - \
        -o "${work}/define.json" -w '%{http_code}' \
        -H "surreal-ns: ${ns}" \
        -H "surreal-db: ${db}" \
        -H "Accept: application/json" \
        -H "Content-Type: text/plain" \
        --data-binary "DEFINE NAMESPACE IF NOT EXISTS ${ns}; DEFINE DATABASE IF NOT EXISTS ${db};" \
        --max-time 60 \
        "http://127.0.0.1:${port}/sql")"; then
        throwaway_report_memory_cap "${mem}" || true
        return 1
    fi
    if ! require_statements_ok "${work}/define.json" "${http}" "define namespace"; then
        throwaway_report_memory_cap "${mem}" || true
        return 1
    fi
    if ! http="$(printf 'user = "root:%s"\n' "${pass}" | curl -sS -K - \
        -o "${work}/import.json" -w '%{http_code}' \
        -H "surreal-ns: ${ns}" \
        -H "surreal-db: ${db}" \
        -H "Accept: application/json" \
        -H "Content-Type: application/octet-stream" \
        --data-binary @"${surql}" \
        --max-time 600 \
        "http://127.0.0.1:${port}/import")"; then
        throwaway_report_memory_cap "${mem}" || true
        return 1
    fi
    if ! require_statements_ok "${work}/import.json" "${http}" "throwaway import"; then
        throwaway_report_memory_cap "${mem}" || echo "error: throwaway import failed." >&2
        return 1
    fi
    if ! http="$(printf 'user = "root:%s"\n' "${pass}" | curl -sS -K - \
        -o "${work}/info.json" -w '%{http_code}' \
        -H "surreal-ns: ${ns}" \
        -H "surreal-db: ${db}" \
        -H "Accept: application/json" \
        -H "Content-Type: text/plain" \
        --data-binary "INFO FOR DB;" \
        --max-time 120 \
        "http://127.0.0.1:${port}/sql")"; then
        throwaway_report_memory_cap "${mem}" || true
        return 1
    fi
    if ! require_statements_ok "${work}/info.json" "${http}" "INFO FOR DB"; then
        throwaway_report_memory_cap "${mem}" || true
        return 1
    fi
    if ! python3 -B - "${work}/info.json" > "${work}/tables" <<'PY'
import json, sys
body = json.load(open(sys.argv[1], encoding="utf-8"))
tables = body[0].get("result", {}).get("tables")
if not isinstance(tables, dict):
    sys.exit("INFO FOR DB did not return a tables object")
for name in tables:
    print(name)
PY
    then
        return 1
    fi
    : > "${counts_out}" || return 1
    while IFS= read -r table || [[ -n "${table}" ]]; do
        [[ -z "${table}" ]] && continue
        if [[ ! "${table}" =~ ^[A-Za-z_][A-Za-z0-9_]*$ ]]; then
            echo "error: refusing unexpected table name from the throwaway database." >&2
            return 1
        fi
        if ! http="$(printf 'user = "root:%s"\n' "${pass}" | curl -sS -K - \
            -o "${work}/count.json" -w '%{http_code}' \
            -H "surreal-ns: ${ns}" \
            -H "surreal-db: ${db}" \
            -H "Accept: application/json" \
            -H "Content-Type: text/plain" \
            --data-binary "SELECT count() FROM ${table} GROUP ALL;" \
            --max-time 120 \
            "http://127.0.0.1:${port}/sql")"; then
            throwaway_report_memory_cap "${mem}" || true
            return 1
        fi
        if ! require_statements_ok "${work}/count.json" "${http}" "count ${table}"; then
            throwaway_report_memory_cap "${mem}" || true
            return 1
        fi
        count_value="$(python3 -B - "${work}/count.json" <<'PY'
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
        printf '%s\t%s\n' "${table}" "${count_value}" >> "${counts_out}" || return 1
    done < "${work}/tables"
    unset pass
    remove_count_container || return 1
}
