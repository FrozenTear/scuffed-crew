#!/usr/bin/env bash
# Start a throwaway SurrealDB, import one .surql, and write per-table counts.
# The container listens on 127.0.0.1 only, uses memory storage, and is not
# attached to a compose network. Credentials are throwaway and travel to
# curl on stdin. Callers remove the container from their EXIT trap via
# remove_count_container. surreal_throwaway_counts also removes it when the
# import and the counts succeed.
#
# surreal_throwaway_counts IMAGE SURQL NS DB COUNTS_OUT CONTAINER_NAME
# COUNTS_OUT is name<TAB>count lines. Table names that are not identifiers
# fail the run. An import response that is not a non-empty list of status
# OK statements fails the run, including HTTP 200 with status ERR.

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
    [[ -n "${COUNT_CONTAINER_NAME}" ]] || return 0
    case "${COUNT_CONTAINER_NAME}" in
        scuffed-backup-count-*|scuffed-restore-check-*) ;;
        *)
            echo "error: refusing to remove unexpected container ${COUNT_CONTAINER_NAME}" >&2
            return 1
            ;;
    esac
    container_cli rm -f "${COUNT_CONTAINER_NAME}" >/dev/null 2>&1 || true
    COUNT_CONTAINER_NAME=""
    if [[ -n "${COUNT_WORK}" ]]; then
        rm -rf "${COUNT_WORK}"
        COUNT_WORK=""
    fi
}

# Exit 0 only when every statement status is OK. SurrealDB 3.2.3 /import
# answers [] on success, so an empty list is OK for the import only. An
# error object, a non-JSON body, or any status other than OK fails.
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

surreal_throwaway_counts() {
    local image="$1"
    local surql="$2"
    local ns="$3"
    local db="$4"
    local counts_out="$5"
    local name="$6"
    local work pass env_file port http ready table count_value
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
    work="$(mktemp -d)"
    chmod 700 "${work}"
    COUNT_WORK="${work}"
    COUNT_CONTAINER_NAME="${name}"
    pass="$(od -An -tx1 -N 18 /dev/urandom | tr -d ' \n')"
    env_file="${work}/throwaway.env"
    printf 'SURREAL_USER=root\nSURREAL_PASS=%s\n' "${pass}" > "${env_file}"
    chmod 600 "${env_file}"
    # Default network only. Do not pass the compose network.
    container_cli run -d \
        --name "${name}" \
        --pull=never \
        --user 0:0 \
        -p "127.0.0.1::8000" \
        --env-file "${env_file}" \
        "${image}" \
        start memory >/dev/null
    port="$(container_cli inspect "${name}" --format '{{(index (index .NetworkSettings.Ports "8000/tcp") 0).HostPort}}')"
    if [[ -z "${port}" || ! "${port}" =~ ^[0-9]+$ ]]; then
        echo "error: throwaway container has no localhost port." >&2
        return 1
    fi
    ready=0
    for _ in $(seq 1 60); do
        if curl -sS -f --max-time 2 "http://127.0.0.1:${port}/version" >/dev/null 2>&1; then
            ready=1
            break
        fi
        sleep 1
    done
    if [[ "${ready}" != 1 ]]; then
        echo "error: throwaway SurrealDB did not answer GET /version on 127.0.0.1:${port}." >&2
        return 1
    fi
    http="$(printf 'user = "root:%s"\n' "${pass}" | curl -sS -K - \
        -o "${work}/define.json" -w '%{http_code}' \
        -H "surreal-ns: ${ns}" \
        -H "surreal-db: ${db}" \
        -H "Accept: application/json" \
        -H "Content-Type: text/plain" \
        --data-binary "DEFINE NAMESPACE IF NOT EXISTS ${ns}; DEFINE DATABASE IF NOT EXISTS ${db};" \
        --max-time 60 \
        "http://127.0.0.1:${port}/sql")" || return 1
    require_statements_ok "${work}/define.json" "${http}" "define namespace" || return 1
    http="$(printf 'user = "root:%s"\n' "${pass}" | curl -sS -K - \
        -o "${work}/import.json" -w '%{http_code}' \
        -H "surreal-ns: ${ns}" \
        -H "surreal-db: ${db}" \
        -H "Accept: application/json" \
        -H "Content-Type: application/octet-stream" \
        --data-binary @"${surql}" \
        --max-time 600 \
        "http://127.0.0.1:${port}/import")" || return 1
    if ! require_statements_ok "${work}/import.json" "${http}" "throwaway import"; then
        echo "error: throwaway import failed." >&2
        return 1
    fi
    http="$(printf 'user = "root:%s"\n' "${pass}" | curl -sS -K - \
        -o "${work}/info.json" -w '%{http_code}' \
        -H "surreal-ns: ${ns}" \
        -H "surreal-db: ${db}" \
        -H "Accept: application/json" \
        -H "Content-Type: text/plain" \
        --data-binary "INFO FOR DB;" \
        --max-time 120 \
        "http://127.0.0.1:${port}/sql")" || return 1
    require_statements_ok "${work}/info.json" "${http}" "INFO FOR DB" || return 1
    python3 -B - "${work}/info.json" > "${work}/tables" <<'PY'
import json, sys
body = json.load(open(sys.argv[1], encoding="utf-8"))
tables = body[0].get("result", {}).get("tables")
if not isinstance(tables, dict):
    sys.exit("INFO FOR DB did not return a tables object")
for name in tables:
    print(name)
PY
    : > "${counts_out}"
    while IFS= read -r table || [[ -n "${table}" ]]; do
        [[ -z "${table}" ]] && continue
        if [[ ! "${table}" =~ ^[A-Za-z_][A-Za-z0-9_]*$ ]]; then
            echo "error: refusing unexpected table name from the throwaway database." >&2
            return 1
        fi
        http="$(printf 'user = "root:%s"\n' "${pass}" | curl -sS -K - \
            -o "${work}/count.json" -w '%{http_code}' \
            -H "surreal-ns: ${ns}" \
            -H "surreal-db: ${db}" \
            -H "Accept: application/json" \
            -H "Content-Type: text/plain" \
            --data-binary "SELECT count() FROM ${table} GROUP ALL;" \
            --max-time 120 \
            "http://127.0.0.1:${port}/sql")" || return 1
        require_statements_ok "${work}/count.json" "${http}" "count ${table}" || return 1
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
        printf '%s\t%s\n' "${table}" "${count_value}" >> "${counts_out}"
    done < "${work}/tables"
    unset pass
    remove_count_container
}
