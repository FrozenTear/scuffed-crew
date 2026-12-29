#!/usr/bin/env bash
# Local checks for the nightly backup and the restore check.
# Stubs on PATH stand in for curl, podman, and restic. No database, no network.
#
# A green run means: the manifest is written, an empty export fails and is
# not snapshotted, a row-count mismatch fails the restore check, a failed
# import still deletes the temp dir and removes only the throwaway container,
# and the database password never appears in curl, podman, or restic argv.

set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
# shellcheck source=lib/encryption-key.sh
source "${SCRIPT_DIR}/lib/encryption-key.sh"
# shellcheck source=lib/restic-access.sh
source "${SCRIPT_DIR}/lib/restic-access.sh"

fail() {
    echo "FAIL: $*" >&2
    exit 1
}

BASE="$(mktemp -d)"
trap 'rm -rf "${BASE}"' EXIT
STATE="${BASE}/state"
BIN="${BASE}/bin"
TMPDIR_TEST="${BASE}/tmp"
mkdir -p "${STATE}" "${BIN}" "${TMPDIR_TEST}"

SECRET='s3cret-db'
KEYMAT='abc123key'
RESTIC_PW='restic-pw-value'

cat > "${BASE}/secrets.env" <<EOF
# fixture, not a live secret
SURREALDB_USER=root
SURREALDB_PASSWORD=${SECRET}
SURREALDB_NS=scuffed_crew
SURREALDB_DB=main
ENCRYPTION_KEY=${KEYMAT}
ENCRYPTION_KEY_VERSION=1
EOF
chmod 600 "${BASE}/secrets.env"

printf '%s\n' "${RESTIC_PW}" > "${BASE}/restic-password"
chmod 600 "${BASE}/restic-password"

printf '%s\n' "${SECRET}" > "${STATE}/container-pass"
printf '%s\n' 'root' > "${STATE}/container-user"
printf '%s\n' 'abc123key' > "${STATE}/container-key"
chmod 600 "${STATE}/container-pass"

cp "${SCRIPT_DIR}/testdata/surreal-3.2.3-export.surql" "${STATE}/export.surql"

cat > "${STATE}/info.json" <<'EOF'
[{"status":"OK","time":"1s","result":{"tables":{"member":"DEFINE TABLE member","member_of":"DEFINE TABLE member_of","team":"DEFINE TABLE team"}}}]
EOF

printf 'member\t2\nmember_of\t1\nteam\t1\n' > "${STATE}/counts"
printf '01\n' > "${STATE}/container-key-version"

cat > "${BIN}/curl" <<'STUB'
#!/usr/bin/env bash
set -euo pipefail
state="${SCUFFED_STUB_STATE:?}"
printf '%q ' curl "$@" >> "${state}/curl-argv"
echo >> "${state}/curl-argv"

args=("$@")
url=""
data=""
kdash=0
outfile=""
writeout=0
dump_header=""
i=0
while [[ ${i} -lt ${#args[@]} ]]; do
    a="${args[$i]}"
    case "${a}" in
        -K)
            i=$((i + 1))
            if [[ "${args[$i]:-}" == "-" ]]; then
                kdash=1
            fi
            ;;
        -o|--output|--data|--data-binary|--data-raw|--max-time|--connect-timeout|--retry|-H|--header|-X|--request|-w|--write-out|-D|--dump-header)
            i=$((i + 1))
            case "${a}" in
                --data|--data-binary|--data-raw) data="${args[$i]}" ;;
                -o|--output) outfile="${args[$i]}" ;;
                -w|--write-out) writeout=1 ;;
                -D|--dump-header) dump_header="${args[$i]}" ;;
            esac
            ;;
        -s|-S|-sS|-f|-fsS|-sf|--fail|--silent|--show-error|--retry-all-errors)
            ;;
        http://*|https://*)
            url="${a}"
            ;;
        *)
            echo "curl stub: unexpected argument ${a}" >&2
            exit 2
            ;;
    esac
    i=$((i + 1))
done

if [[ "${kdash}" == 1 ]]; then
    cat > "${state}/curl-stdin.last"
    cat "${state}/curl-stdin.last" >> "${state}/curl-stdin"
    printf '\n' >> "${state}/curl-stdin"
fi
if [[ -z "${url}" && -f "${state}/curl-stdin.last" ]]; then
    url="$(sed -n 's/^url = "\(.*\)"/\1/p' "${state}/curl-stdin.last" | tail -1)"
fi
printf '%s\n' "${url}" >> "${state}/curl-urls"
body="${state}/curl-body"
: > "${body}"

emit() {
    if [[ -n "${outfile}" ]]; then
        cp "${body}" "${outfile}"
        if [[ "${writeout}" == 1 ]]; then
            printf '200'
        fi
    else
        cat "${body}"
    fi
}

case "${url}" in
    */export)
        if [[ -f "${state}/export_empty" ]]; then
            : > "${body}"
        else
            cat "${state}/export.surql" > "${body}"
        fi
        if [[ -n "${dump_header}" ]]; then
            if [[ -f "${state}/export_content_length" ]]; then
                printf 'HTTP/1.1 200 OK\r\nContent-Length: %s\r\n\r\n' \
                    "$(cat "${state}/export_content_length")" > "${dump_header}"
            else
                printf 'HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n' > "${dump_header}"
            fi
        fi
        ;;
    */import)
        if [[ -f "${state}/import_fail" ]]; then
            echo "curl stub: import rejected" >&2
            exit 22
        fi
        if [[ -f "${state}/import_err" ]]; then
            printf '[{"result":"boom","status":"ERR","time":"1s"}]\n' > "${body}"
        else
            printf '[{"result":null,"status":"OK","time":"1s"}]\n' > "${body}"
        fi
        ;;
    */sql)
        counts_file="${state}/counts"
        info_file="${state}/info.json"
        case "${url}" in
            http://surrealdb:*)
                [[ -f "${state}/live-counts" ]] && counts_file="${state}/live-counts"
                [[ -f "${state}/live-info.json" ]] && info_file="${state}/live-info.json"
                ;;
        esac
        if [[ "${data}" == "INFO FOR DB;" ]]; then
            if [[ "${url}" != http://surrealdb:* && -f "${state}/info-no-tables" ]]; then
                printf '[{"status":"OK","result":{}}]\n' > "${body}"
            else
                cat "${info_file}" > "${body}"
            fi
        elif [[ "${data}" == DEFINE\ * ]]; then
            printf '[{"result":null,"status":"OK","time":"1s"}]\n' > "${body}"
        elif [[ "${data}" == SELECT\ count\(\)\ FROM\ * ]]; then
            if [[ "${url}" != http://surrealdb:* && -f "${state}/count_fail" ]]; then
                printf '[{"result":"count failed","status":"ERR","time":"1s"}]\n' > "${body}"
            else
                table="$(printf '%s' "${data}" | sed -n 's/.*FROM \([A-Za-z0-9_]*\).*/\1/p')"
                n="$(awk -v t="${table}" '$1==t { print $2 }' "${counts_file}")"
                [[ -n "${n}" ]] || { echo "curl stub: no count for ${table}" >&2; exit 2; }
                printf '[{"result":[{"count":%s}],"status":"OK","time":"1s"}]\n' "${n}" > "${body}"
            fi
        else
            echo "curl stub: unexpected sql" >&2
            exit 2
        fi
        ;;
    */version)
        if [[ -f "${state}/version-fail" ]]; then
            echo "curl stub: version down" >&2
            exit 22
        fi
        printf 'surrealdb-3.2.3\n' > "${body}"
        ;;
    *healthchecks.example*)
        exit 0
        ;;
    *)
        echo "curl stub: unexpected url ${url}" >&2
        exit 2
        ;;
esac
emit
STUB

cat > "${BIN}/podman" <<'STUB'
#!/usr/bin/env bash
set -euo pipefail
state="${SCUFFED_STUB_STATE:?}"
printf '%q ' podman "$@" >> "${state}/podman-argv"
echo >> "${state}/podman-argv"

cmd="${1:?}"
shift
case "${cmd}" in
    ps)
        if [[ -f "${state}/ps-fail" ]]; then
            echo "podman ps failed" >&2
            exit 125
        fi
        filter=""
        while [[ $# -gt 0 ]]; do
            case "$1" in
                --filter) filter="${2:-}"; shift 2 ;;
                *) shift ;;
            esac
        done
        if [[ "${filter}" == label=scuffed.backup.throwaway=1 && -f "${state}/stale-throwaway" ]]; then
            cat "${state}/stale-throwaway"
            exit 0
        fi
        if [[ -f "${state}/ps-names" ]]; then
            if [[ -n "${filter}" ]]; then
                want="${filter#*=}"
                grep -F -- "${want}" "${state}/ps-names" || true
            else
                cat "${state}/ps-names"
            fi
        fi
        exit 0
        ;;
    logs)
        if [[ -f "${state}/logs-fail" ]]; then
            echo "podman logs failed" >&2
            exit 1
        fi
        if [[ -f "${state}/export-task-failed" ]]; then
            echo "Export task failed" >&2
        fi
        exit 0
        ;;
    volume)
        sub="${1:-}"
        shift || true
        if [[ "${sub}" == inspect ]]; then
            if [[ -f "${state}/podman-inspect-fail" ]]; then
                echo "podman-boom: inspect refused" >&2
                exit 1
            fi
            name=""
            while [[ $# -gt 0 ]]; do
                case "$1" in
                    --format|-f) shift 2 ;;
                    *) name="$1"; shift ;;
                esac
            done
            if [[ -f "${state}/miss-volume" ]]; then
                while IFS= read -r suffix; do
                    [[ -z "${suffix}" ]] && continue
                    case "${name}" in
                        "${suffix}"|*"_${suffix}")
                            echo "Error: no such volume ${name}" >&2
                            exit 1
                            ;;
                    esac
                done < "${state}/miss-volume"
            fi
            case "${name}" in
                *strfry-data*|*hero-icons-data*|*packs-data*)
                    echo "Error: no such volume ${name}" >&2
                    exit 1
                    ;;
            esac
            dir="${state}/vols/${name}"
            mkdir -p "${dir}"
            printf 'x\n' > "${dir}/keep"
            printf '%s\n' "${dir}"
            exit 0
        fi
        exit 0
        ;;
    inspect)
        fmt=""
        target=""
        while [[ $# -gt 0 ]]; do
            case "$1" in
                --format|-f) fmt="$2"; shift 2 ;;
                *) target="$1"; shift ;;
            esac
        done
        if [[ "${fmt}" == *Mounts* ]]; then
            case "${target}" in
                *surrealdb*)
                    if [[ -f "${state}/ambiguous-db" ]]; then
                        printf 'surrealdb-data|/data\nscuffed-crew_surrealdb-data|/data\n'
                    else
                        printf 'surrealdb-data|/data\n'
                    fi
                    ;;
                *)
                    if [[ -f "${state}/miss-volume" ]] && grep -qx 'uploads-data' "${state}/miss-volume"; then
                        printf 'reports-data|/app/data/reports\n'
                    else
                        printf 'uploads-data|/app/data/uploads\nreports-data|/app/data/reports\n'
                    fi
                    ;;
            esac
            exit 0
        fi
        if [[ "${fmt}" == *ImageName* || "${fmt}" == *Config.Image* ]]; then
            if [[ -f "${state}/image-ref" ]]; then
                cat "${state}/image-ref"
            else
                printf '%s\n' 'docker.io/surrealdb/surrealdb:v3.2.3'
            fi
            exit 0
        fi
        if [[ "${fmt}" == *OOMKilled* ]]; then
            if [[ -f "${state}/oom-killed" ]]; then
                printf 'true\n'
            else
                printf 'false\n'
            fi
            exit 0
        fi
        if [[ "${fmt}" == *HostPort* ]]; then
            printf '%s\n' '18080'
            exit 0
        fi
        if [[ "${fmt}" == *State.Running* ]]; then
            printf '%s\n' 'false'
            exit 0
        fi
        if [[ "${fmt}" == *IPAddress* ]]; then
            printf '%s\n' '10.89.0.5'
            exit 0
        fi
        echo "podman stub: unexpected inspect ${fmt}" >&2
        exit 2
        ;;
    exec)
        while [[ $# -gt 0 ]]; do
            case "$1" in
                -i|-t|-d) shift ;;
                -e|-u|--user|--workdir) shift 2 ;;
                --) shift; break ;;
                -*) echo "podman stub: unexpected exec flag $1" >&2; exit 2 ;;
                *) break ;;
            esac
        done
        # Drop the container name. Inject the container environment from
        # files, not from the host process, and not from -e flags.
        shift
        unset SURREALDB_PASSWORD SURREALDB_USER SURREALDB_ROOT_PASSWORD SURREAL_PASS \
            ENCRYPTION_KEY ENCRYPTION_KEY_PREVIOUS ENCRYPTION_KEY_VERSION EK_KEY || true
        SURREALDB_USER="$(cat "${state}/container-user")"
        SURREALDB_PASSWORD="$(cat "${state}/container-pass")"
        ENCRYPTION_KEY="$(cat "${state}/container-key")"
        export SURREALDB_USER SURREALDB_PASSWORD ENCRYPTION_KEY
        if [[ -f "${state}/container-key-version" ]]; then
            ENCRYPTION_KEY_VERSION="$(cat "${state}/container-key-version")"
        else
            ENCRYPTION_KEY_VERSION=1
        fi
        export ENCRYPTION_KEY_VERSION
        export ENCRYPTION_KEY_PREVIOUS=
        export SURREALDB_NS=scuffed_crew
        export SURREALDB_DB=main
        exec "$@"
        ;;
    run)
        prev=""
        for arg in "$@"; do
            if [[ "${prev}" == --env-file || "${prev}" == --env-file=* ]]; then
                :
            fi
            if [[ "${prev}" == --env-file ]]; then
                cp "${arg}" "${state}/throwaway.env.copy"
                chmod 600 "${state}/throwaway.env.copy"
            fi
            prev="${arg}"
        done
        printf 'fakeid\n'
        ;;
    rm)
        printf '%q ' podman rm "$@" >> "${state}/podman-rm"
        echo >> "${state}/podman-rm"
        if [[ -f "${state}/rm-fail" ]]; then
            echo "podman rm failed" >&2
            exit 1
        fi
        ;;
    cp)
        exit 0
        ;;
    *)
        echo "podman stub: unexpected command ${cmd}" >&2
        exit 2
        ;;
esac
STUB

cat > "${BIN}/restic" <<'STUB'
#!/usr/bin/env bash
set -euo pipefail
state="${SCUFFED_STUB_STATE:?}"
printf '%q ' restic "$@" >> "${state}/restic-argv"
echo >> "${state}/restic-argv"
# Skip -o sftp.command=... before the subcommand. The full argv is already logged.
while [[ $# -gt 0 ]]; do
    case "$1" in
        -o)
            shift 2
            ;;
        -o*)
            shift
            ;;
        *)
            break
            ;;
    esac
done
cmd="${1:?}"
shift
case "${cmd}" in
    backup)
        if [[ -f "${state}/restic-backup-err" ]]; then
            cat "${state}/restic-backup-err" >&2
        fi
        if [[ -f "${state}/restic-backup-rc" ]]; then
            exit "$(cat "${state}/restic-backup-rc")"
        fi
        mkdir -p "${state}/snap"
        for arg in "$@"; do
            if [[ -d "${arg}" ]]; then
                cp -a "${arg}/." "${state}/snap/"
            fi
        done
        ;;
    restore)
        target=""
        prev=""
        for arg in "$@"; do
            if [[ "${prev}" == --target ]]; then
                target="${arg}"
            fi
            prev="${arg}"
        done
        [[ -n "${target}" ]] || { echo "restic stub: no --target" >&2; exit 2; }
        mkdir -p "${target}"
        cp -a "${state}/snap/." "${target}/"
        ;;
    forget|check|snapshots)
        ;;
    *)
        echo "restic stub: unexpected command ${cmd}" >&2
        exit 2
        ;;
esac
STUB

chmod +x "${BIN}/curl" "${BIN}/podman" "${BIN}/restic"

export PATH="${BIN}:${PATH}"
export TMPDIR="${TMPDIR_TEST}"
export SCUFFED_STUB_STATE="${STATE}"
export SCUFFED_SECRETS_FILE="${BASE}/secrets.env"
export SCUFFED_BACKUP_ENV_FILE="${BASE}/no-such-backup.env"
export SCUFFED_DB_CONTAINER=scuffed-crew-surrealdb-1
export SCUFFED_SITE_CONTAINER=scuffed-crew_site-server_1
export RESTIC_REPOSITORY='sftp:backup@backup.example:/srv/restic/scuffed-crew'
export RESTIC_PASSWORD_FILE="${BASE}/restic-password"
unset RESTIC_PASSWORD BACKUP_ALLOW_LOCAL_REPO SFTP_COMMAND SCUFFED_THROWAWAY_MEMORY || true
export HEALTHCHECKS_URL=http://healthchecks.example/backup
export HEALTHCHECKS_RESTORE_URL=http://healthchecks.example/restore
export SCUFFED_BACKUP_STAGE="${BASE}/stage"
export SCUFFED_BACKUP_OK="${BASE}/backup.ok"
export SCUFFED_BACKUP_WDAY=1

reset_logs() {
    : > "${STATE}/curl-argv"
    : > "${STATE}/curl-stdin"
    : > "${STATE}/curl-urls"
    : > "${STATE}/podman-argv"
    : > "${STATE}/podman-rm"
    : > "${STATE}/restic-argv"
    rm -f "${STATE}/throwaway.env.copy" "${STATE}/export_empty" "${STATE}/import_fail" \
        "${STATE}/miss-volume" "${STATE}/restic-backup-rc" "${STATE}/restic-backup-err" \
        "${STATE}/ambiguous-db" "${STATE}/podman-inspect-fail" "${STATE}/curl-stdin.last" \
        "${STATE}/import_err" "${STATE}/count_fail" "${STATE}/export_content_length" \
        "${STATE}/export-task-failed" "${STATE}/logs-fail" "${STATE}/info-no-tables" \
        "${STATE}/live-counts" "${STATE}/live-info.json" "${STATE}/stale-throwaway" \
        "${STATE}/rm-fail" "${STATE}/image-ref" "${STATE}/oom-killed" \
        "${STATE}/version-fail"
    cp "${SCRIPT_DIR}/testdata/surreal-3.2.3-export.surql" "${STATE}/export.surql"
}

assert_no_secret_argv() {
    local label="$1"
    python3 - "${STATE}" "${SECRET}" "${KEYMAT}" "${RESTIC_PW}" "${label}" <<'PY'
import pathlib, sys
state, secret, keymat, restic_pw, label = sys.argv[1:]
needles = [secret.encode(), keymat.encode(), restic_pw.encode()]
for name in ("podman-argv", "curl-argv", "restic-argv"):
    data = pathlib.Path(state, name).read_bytes()
    for needle in needles:
        if needle in data:
            sys.exit(f"{label}: {needle!r} found in {name}")
PY
}

assert_clean_tmp() {
    local left
    left="$(find "${TMPDIR_TEST}" -mindepth 1 -print)"
    [[ -z "${left}" ]] || fail "temp files left behind: ${left}"
}

echo "== manifest, argv, empty volumes excluded =="
reset_logs
out="$("${SCRIPT_DIR}/backup.sh")"
printf '%s\n' "${out}" | grep -q 'hero-icons-data' || fail "backup did not mention hero-icons-data"
printf '%s\n' "${out}" | grep -q 'packs-data' || fail "backup did not mention packs-data"
printf '%s\n' "${out}" | grep -q 'Skipping restic forget' || fail "weekday run pruned"
[[ -f "${STATE}/snap/manifest.json" ]] || fail "manifest was not written into the snapshot"
[[ -f "${STATE}/snap/scuffed_crew_main.surql" ]] || fail "surql was not written into the snapshot"
python3 -B - "${STATE}/snap/manifest.json" "${STATE}/snap/scuffed_crew_main.surql" <<'PY'
import hashlib, json, sys
doc = json.load(open(sys.argv[1], encoding="utf-8"))
assert doc["tables"] == {"member": 2, "member_of": 1, "team": 1}, doc["tables"]
assert doc["surrealdb_image"] == "docker.io/surrealdb/surrealdb:v3.2.3", doc["surrealdb_image"]
assert doc["surrealdb_image_tag"] == "v3.2.3", doc["surrealdb_image_tag"]
assert doc["namespace"] == "scuffed_crew"
assert doc["database"] == "main"
digest = hashlib.sha256(open(sys.argv[2], "rb").read()).hexdigest()
assert doc["export_sha256"] == digest, doc.get("export_sha256")
PY
[[ ! -e "${STATE}/snap/counts.tsv" ]] || fail "counts.tsv was snapshotted"
grep -q -- '--user' "${STATE}/podman-argv" && fail "throwaway runs as host root"
[[ "$(grep -c '/export$' "${STATE}/curl-urls")" -eq 1 ]] || fail "success path did not export exactly once"
grep -q 'http://surrealdb:8000/export' "${STATE}/curl-urls" || fail "export did not use /export"
grep -q 'http://surrealdb:8000/import' "${STATE}/curl-urls" && fail "backup imported into the live database"
grep -q 'http://127.0.0.1:18080/import' "${STATE}/curl-urls" || fail "backup did not import into the throwaway"
grep -q 'memory' "${STATE}/podman-argv" || fail "throwaway did not use memory storage"
grep -q '127.0.0.1::8000' "${STATE}/podman-argv" || fail "throwaway port is not bound to localhost"
python3 -B - "${STATE}/podman-argv" <<'PY'
import shlex, sys
runs = []
for line in open(sys.argv[1], encoding="utf-8"):
    line = line.strip()
    if not line.startswith("podman run "):
        continue
    argv = shlex.split(line)
    if len(argv) >= 2 and argv[1] == "run":
        runs.append(argv)
if len(runs) != 1:
    sys.exit(f"expected one podman run, got {len(runs)}")
argv = runs[0]

def flag(name):
    if name not in argv:
        sys.exit(f"missing {name} in {argv}")
    return argv[argv.index(name) + 1]

mem = flag("--memory")
swap = flag("--memory-swap")
if mem != swap or mem != "2g":
    sys.exit(f"memory cap {mem!r} swap {swap!r}, want 2g and no swap")
start = argv.index("start")
image = argv[start - 1]
if image != "docker.io/surrealdb/surrealdb:v3.2.3":
    sys.exit(f"throwaway image {image}")
if argv[start:start + 2] != ["start", "memory"]:
    sys.exit(f"storage args {argv[start:start + 2]}")
if "127.0.0.1::8000" not in argv:
    sys.exit("published port is not 127.0.0.1")
PY
grep -q 'scuffed-backup-count-' "${STATE}/podman-rm" || fail "backup did not remove the throwaway"
grep -q 'scuffed-crew_internal' "${STATE}/podman-argv" && fail "throwaway joined the compose network"
if [[ -f "${STATE}/throwaway.env.copy" ]]; then
    python3 -B - "${STATE}/throwaway.env.copy" "${STATE}/podman-argv" "${STATE}/curl-argv" <<'PY'
import pathlib, sys
env, podman, curl = sys.argv[1:]
text = pathlib.Path(env).read_text(encoding="utf-8")
password = ""
for line in text.splitlines():
    if line.startswith("SURREAL_PASS="):
        password = line.split("=", 1)[1]
if not password:
    sys.exit("throwaway env has no password")
blob = pathlib.Path(podman).read_text(encoding="utf-8") + pathlib.Path(curl).read_text(encoding="utf-8")
if password in blob:
    sys.exit("throwaway password appeared in argv")
PY
fi
grep -q 'user = "root:'"${SECRET}"'"' "${STATE}/curl-stdin" || fail "curl did not read credentials on stdin"
assert_no_secret_argv "backup"
grep -q 'hero-icons-data' "${STATE}/restic-argv" && fail "restic argv includes hero-icons-data"
grep -q 'packs-data' "${STATE}/restic-argv" && fail "restic argv includes packs-data"
grep -q 'forget' "${STATE}/restic-argv" && fail "forget ran on a non-Sunday"
grep -q 'sftp.command' "${STATE}/restic-argv" && fail "sftp.command was passed while SFTP_COMMAND was unset"
grep -q 'healthchecks.example' "${STATE}/curl-argv" && fail "healthchecks URL was in curl argv"
grep -q 'url = "http://healthchecks.example/backup/start"' "${STATE}/curl-stdin" || fail "backup did not ping /start on stdin"
assert_clean_tmp
# The staged snapshot must still be there (the stub copy, not the temp dir).
[[ -f "${STATE}/snap/secrets.env" ]] || fail "secrets.env missing from snapshot"
[[ -f "${STATE}/snap/encryption-key.fingerprint" ]] || fail "fingerprint missing from snapshot"

echo "== Sunday prune keeps 14 daily, 8 weekly, 6 monthly =="
reset_logs
# Keep the snap contents. reset_logs does not delete snap.
export SCUFFED_BACKUP_WDAY=7
"${SCRIPT_DIR}/backup.sh" >/dev/null
grep -q -- '--keep-daily 14' "${STATE}/restic-argv" || fail "keep-daily 14 missing"
grep -q -- '--keep-weekly 8' "${STATE}/restic-argv" || fail "keep-weekly 8 missing"
grep -q -- '--keep-monthly 6' "${STATE}/restic-argv" || fail "keep-monthly 6 missing"
grep -q -- '--prune' "${STATE}/restic-argv" || fail "prune missing"
grep -q -- '--keep-yearly' "${STATE}/restic-argv" && fail "keep-yearly was set"
grep -F -q -- '--group-by' "${STATE}/restic-argv" || fail "forget is missing --group-by"
grep -F -q 'host\,tags' "${STATE}/restic-argv" || fail "forget is not grouped by host,tags"
grep -q 'sftp.command' "${STATE}/restic-argv" && fail "Sunday prune passed sftp.command while SFTP_COMMAND was unset"
assert_no_secret_argv "sunday backup"
export SCUFFED_BACKUP_WDAY=1

echo "== empty export fails and does not snapshot =="
reset_logs
rm -rf "${STATE}/snap"
mkdir -p "${STATE}/snap"
touch "${STATE}/export_empty"
if "${SCRIPT_DIR}/backup.sh" >"${STATE}/empty.out" 2>"${STATE}/empty.err"; then
    fail "empty export was accepted"
fi
grep -q 'empty (0 bytes)' "${STATE}/empty.err" || fail "empty export error text missing: $(cat "${STATE}/empty.err")"
grep -q 'backup' "${STATE}/restic-argv" && fail "empty export still ran restic backup"
assert_clean_tmp
assert_no_secret_argv "empty export"
rm -f "${STATE}/export_empty"

echo "== restore check success, localhost only, weekly data check =="
reset_logs
export SCUFFED_BACKUP_WDAY=7
# Rebuild a snapshot the restore stub can copy, including secrets.
rm -rf "${STATE}/snap"
mkdir -p "${STATE}/snap"
cp "${STATE}/export.surql" "${STATE}/snap/scuffed_crew_main.surql"
python3 -B - "${STATE}/snap/manifest.json" "${STATE}/snap/scuffed_crew_main.surql" <<'PY'
import hashlib, json, sys
doc = {
    "surrealdb_image": "docker.io/surrealdb/surrealdb:v3.2.3",
    "surrealdb_image_tag": "v3.2.3",
    "namespace": "scuffed_crew",
    "database": "main",
    "generated_at": "2026-12-07T03:00:00+01:00",
    "export_sha256": hashlib.sha256(open(sys.argv[2], "rb").read()).hexdigest(),
    "tables": {"member": 2, "member_of": 1, "team": 1},
}
with open(sys.argv[1], "w", encoding="utf-8") as fh:
    json.dump(doc, fh)
    fh.write("\n")
PY
stage_secrets_for_backup "${STATE}/snap" "${BASE}/secrets.env"
check_out="$("${SCRIPT_DIR}/restore-check.sh")"
printf '%s\n' "${check_out}" | grep -q 'row counts match the manifest' || fail "success path did not match counts"
printf '%s\n' "${check_out}" | grep -q 'encryption key matches' || fail "success path did not check the key"
printf '%s\n' "${check_out}" | grep -q 'restic check --read-data-subset=10%' || fail "Sunday did not run restic check"
grep -q -- '--read-data-subset=10%' "${STATE}/restic-argv" || fail "restic check args missing"
grep -F -q -- '--include' "${STATE}/restic-argv" || fail "restore did not pass --include"
grep -F -q 'surql' "${STATE}/restic-argv" || fail "restore include missed the surql"
grep -F -q 'manifest.json' "${STATE}/restic-argv" || fail "restore include missed the manifest"
grep -F -q 'secrets.env' "${STATE}/restic-argv" || fail "restore include missed secrets.env"
grep -F -q 'encryption-key.fingerprint' "${STATE}/restic-argv" || fail "restore include missed the fingerprint"
printf '%s\n' "${check_out}" | grep -q 'running site-server key matches' || fail "did not compare the running site-server key"
grep -q 'sftp.command' "${STATE}/restic-argv" && fail "restore check passed sftp.command while SFTP_COMMAND was unset"
grep -q 'http://surrealdb:8000' "${STATE}/curl-urls" && fail "restore check called the live database"
grep -q 'http://127.0.0.1:18080/import' "${STATE}/curl-urls" || fail "import was not against localhost"
grep -q 'scuffed-restore-check-' "${STATE}/podman-rm" || fail "throwaway container was not removed on success"
grep -q 'scuffed-crew-surrealdb-1' "${STATE}/podman-rm" && fail "restore check removed the live database"
grep -q 'scuffed-crew_site-server_1' "${STATE}/podman-rm" && fail "restore check removed site-server"
grep -q '127.0.0.1::8000' "${STATE}/podman-argv" || fail "throwaway port is not bound to localhost"
python3 -B - "${STATE}/podman-argv" <<'PY'
import shlex, sys
runs = []
for line in open(sys.argv[1], encoding="utf-8"):
    line = line.strip()
    if not line.startswith("podman run "):
        continue
    argv = shlex.split(line)
    if len(argv) >= 2 and argv[1] == "run":
        runs.append(argv)
if len(runs) != 1:
    sys.exit(f"expected one podman run, got {len(runs)}")
argv = runs[0]
if "--memory" not in argv or "--memory-swap" not in argv:
    sys.exit(f"restore-check throwaway is missing a memory cap: {argv}")
mem = argv[argv.index("--memory") + 1]
swap = argv[argv.index("--memory-swap") + 1]
if mem != swap or mem != "2g":
    sys.exit(f"restore-check memory cap {mem!r} swap {swap!r}, want 2g and no swap")
if "127.0.0.1::8000" not in argv:
    sys.exit("restore-check published port is not 127.0.0.1")
PY
grep -q 'scuffed-crew_internal' "${STATE}/podman-argv" && fail "throwaway joined the compose network"
grep -q 'scuffed-crew-internal' "${STATE}/podman-argv" && fail "throwaway joined the compose network"
[[ -f "${STATE}/throwaway.env.copy" ]] || fail "throwaway env file was not passed to podman"
grep -q "${SECRET}" "${STATE}/throwaway.env.copy" && fail "throwaway container received the live database password"
assert_no_secret_argv "restore success"
assert_clean_tmp
export SCUFFED_BACKUP_WDAY=1

echo "== row-count mismatch fails the restore check =="
reset_logs
printf 'member\t4\nmember_of\t1\nteam\t1\n' > "${STATE}/counts"
if "${SCRIPT_DIR}/restore-check.sh" >"${STATE}/mis.out" 2>"${STATE}/mis.err"; then
    fail "row-count mismatch was accepted"
fi
grep -q 'row count mismatch for member: manifest 2, restored 4' "${STATE}/mis.err" || fail "mismatch text missing: $(cat "${STATE}/mis.err")"
grep -q 'scuffed-restore-check-' "${STATE}/podman-rm" || fail "throwaway was not removed after a mismatch"
grep -q 'scuffed-crew-surrealdb-1' "${STATE}/podman-rm" && fail "mismatch path removed the live database"
assert_clean_tmp
assert_no_secret_argv "mismatch"
# The live password must not be what the throwaway import authenticated as.
python3 - "${STATE}" "${SECRET}" <<'PY'
import pathlib, sys
state, secret = sys.argv[1:]
stdin = pathlib.Path(state, "curl-stdin").read_text(encoding="utf-8")
if f"user = \"root:{secret}\"" in stdin:
    sys.exit("restore check sent the live database password to curl")
if "user = \"root:" not in stdin:
    sys.exit("restore check did not authenticate the throwaway over curl stdin")
PY

echo "== cleanup on import error =="
reset_logs
printf 'member\t2\nmember_of\t1\nteam\t1\n' > "${STATE}/counts"
touch "${STATE}/import_fail"
if "${SCRIPT_DIR}/restore-check.sh" >"${STATE}/imp.out" 2>"${STATE}/imp.err"; then
    fail "failed import was accepted"
fi
grep -q 'throwaway import failed' "${STATE}/imp.err" || fail "import error text missing: $(cat "${STATE}/imp.err")"
grep -q 'scuffed-restore-check-' "${STATE}/podman-rm" || fail "throwaway was not removed after import failure"
grep -q 'scuffed-crew-surrealdb-1' "${STATE}/podman-rm" && fail "import failure removed the live database"
grep -q 'scuffed-crew_site-server_1' "${STATE}/podman-rm" && fail "import failure removed site-server"
assert_clean_tmp
assert_no_secret_argv "import failure"

echo "== sftp.command is passed only when SFTP_COMMAND is set =="
reset_logs
export SFTP_COMMAND='ssh -i /etc/scuffed-crew/backup_ed25519 -o IdentitiesOnly=yes -o UserKnownHostsFile=/etc/scuffed-crew/backup_known_hosts -o BatchMode=yes scuffed-backup@soot -s sftp'
export SCUFFED_BACKUP_WDAY=7
"${SCRIPT_DIR}/backup.sh" >/dev/null
"${SCRIPT_DIR}/restore-check.sh" >/dev/null
checkout_restore="$(cd "${SCRIPT_DIR}/.." && pwd)/data/restore"
before_restore="$(find "${checkout_restore}" -print 2>/dev/null | sort | sha256sum || true)"
SCUFFED_RESTORE_DIR="${BASE}/restore-out" "${SCRIPT_DIR}/restore.sh" latest </dev/null >/dev/null
after_restore="$(find "${checkout_restore}" -print 2>/dev/null | sort | sha256sum || true)"
[[ "${before_restore}" == "${after_restore}" ]] || fail "restore.sh changed the checkout data/restore"
[[ -d "${BASE}/restore-out" ]] || fail "restore.sh did not use SCUFFED_RESTORE_DIR"
python3 - "${STATE}/restic-argv" "${SECRET}" "${KEYMAT}" "${RESTIC_PW}" <<'PY'
import pathlib, shlex, sys
log, secret, keymat, restic_pw = sys.argv[1:]
lines = [ln for ln in pathlib.Path(log).read_text(encoding="utf-8").splitlines() if ln.strip()]
if not lines:
    sys.exit("no restic calls")
seen = set()
for ln in lines:
    args = shlex.split(ln)
    if not args or args[0] != "restic":
        sys.exit("unexpected restic log line: " + ln)
    opt = None
    i = 1
    while i < len(args):
        if args[i] == "-o" and i + 1 < len(args) and args[i + 1].startswith("sftp.command="):
            opt = args[i + 1]
            i += 2
            continue
        break
    if opt is None:
        sys.exit("sftp.command missing: " + ln)
    command = opt.split("=", 1)[1]
    if "/etc/scuffed-crew/backup_ed25519" not in command:
        sys.exit("key path missing from sftp.command")
    if "scuffed-backup@soot" not in command:
        sys.exit("sftp target missing from sftp.command")
    for secret_value in (secret, keymat, restic_pw):
        if secret_value in ln:
            sys.exit("secret in restic argv")
    # ssh and -i must stay inside the option value, not as restic arguments.
    if "ssh" in args or "-i" in args:
        sys.exit("ssh command leaked into restic argv: " + ln)
    # subcommand is the next positional after options
    sub = None
    j = 1
    while j < len(args):
        if args[j] == "-o":
            j += 2
            continue
        if args[j].startswith("-"):
            j += 1
            continue
        sub = args[j]
        break
    if sub:
        seen.add(sub)
for required in ("backup", "forget", "restore", "check"):
    if required not in seen:
        sys.exit("missing restic " + required + " while SFTP_COMMAND is set: " + ",".join(sorted(seen)))
PY
unset SFTP_COMMAND

echo "== a manifest namespace mismatch is refused before import =="
reset_logs
ns_dir="${BASE}/ns-mismatch"
mkdir -p "${ns_dir}"
printf 'OPTION IMPORT;\n' > "${ns_dir}/export.surql"
python3 -B - "${ns_dir}/export.surql" "${ns_dir}/manifest.json" <<'PY'
import hashlib, json, sys
digest = hashlib.sha256(open(sys.argv[1], "rb").read()).hexdigest()
json.dump({"namespace": "other_ns", "database": "main", "export_sha256": digest, "tables": {"member": 1}}, open(sys.argv[2], "w"))
PY
cat > "${ns_dir}/secrets.env" <<'EOF'
SURREALDB_USER=root
SURREALDB_PASSWORD=fixture-pass
SURREALDB_NS=scuffed_crew
SURREALDB_DB=main
EOF
if SCUFFED_DB_CONTAINER=scuffed-count-db SCUFFED_SECRETS_FILE="${ns_dir}/secrets.env" \
    SCUFFED_MANIFEST="${ns_dir}/manifest.json" \
    "${SCRIPT_DIR}/restore.sh" --import-file "${ns_dir}/export.surql" \
    >"${STATE}/ns.out" 2>"${STATE}/ns.err"; then
    fail "a different manifest namespace was accepted"
fi
grep -q 'namespace/database' "${STATE}/ns.err" || fail "namespace mismatch text missing: $(cat "${STATE}/ns.err")"
grep -q '/import' "${STATE}/curl-urls" && fail "namespace mismatch reached /import"

echo "== --copy-volumes refuses a running site-server =="
reset_logs
printf 'scuffed-crew_site-server_1\n' > "${STATE}/ps-names"
vol_dir="${BASE}/vol-guard"
mkdir -p "${vol_dir}/tree/scuffed-crew_uploads-data/_data" "${vol_dir}/tree/scuffed-crew_reports-data/_data"
printf 'keep\n' > "${vol_dir}/tree/scuffed-crew_uploads-data/_data/keep"
if SCUFFED_RESTORE_DIR="${vol_dir}/tree" "${SCRIPT_DIR}/restore.sh" --copy-volumes \
    >"${STATE}/vol.out" 2>"${STATE}/vol.err"; then
    fail "copy-volumes ran while site-server was up"
fi
grep -q 'site-server is running' "${STATE}/vol.err" || fail "volume guard text missing: $(cat "${STATE}/vol.err")"
grep -q 'volume inspect' "${STATE}/podman-argv" && fail "copy-volumes inspected a volume while site-server was up"
rm -f "${STATE}/ps-names"
printf 'scuffed-crew_strfry_1\n' > "${STATE}/ps-names"
if SCUFFED_RESTORE_DIR="${vol_dir}/tree" "${SCRIPT_DIR}/restore.sh" --copy-volumes \
    >"${STATE}/strfry.out" 2>"${STATE}/strfry.err"; then
    fail "copy-volumes ran while strfry was up"
fi
grep -q 'strfry is running' "${STATE}/strfry.err" || fail "strfry guard text missing: $(cat "${STATE}/strfry.err")"
rm -f "${STATE}/ps-names"

echo "== a mismatched export sha256 is refused before import =="
reset_logs
sha_dir="${BASE}/sha-mismatch"
mkdir -p "${sha_dir}"
printf 'OPTION IMPORT;\n' > "${sha_dir}/export.surql"
python3 -B - "${sha_dir}/manifest.json" <<'PY'
import json, sys
json.dump({"namespace": "scuffed_crew", "database": "main", "export_sha256": "0"*64, "tables": {"member": 1}}, open(sys.argv[1], "w"))
PY
if SCUFFED_DB_CONTAINER=scuffed-count-db SCUFFED_SECRETS_FILE="${ns_dir}/secrets.env" \
    SCUFFED_MANIFEST="${sha_dir}/manifest.json" \
    "${SCRIPT_DIR}/restore.sh" --import-file "${sha_dir}/export.surql" \
    >"${STATE}/sha.out" 2>"${STATE}/sha.err"; then
    fail "a mismatched export sha256 was accepted"
fi
grep -q 'export sha256 does not match' "${STATE}/sha.err" || fail "sha mismatch text missing: $(cat "${STATE}/sha.err")"
grep -q '/import' "${STATE}/curl-urls" && fail "sha mismatch reached /import"

echo "== the drill refuses the production volume prefix =="
if SCUFFED_RESTORE_VOLUME_PREFIX=scuffed-crew_ "${SCRIPT_DIR}/test-backup-export-drill.sh" \
    >"${STATE}/prefix.out" 2>"${STATE}/prefix.err"; then
    fail "the drill accepted the production volume prefix"
fi
grep -q 'refuses the production volume prefix' "${STATE}/prefix.err" || fail "prefix guard text missing: $(cat "${STATE}/prefix.err")"

echo "== the drill refuses a production container name =="
reset_logs
if SCUFFED_DRILL_PREFIX=scuffed-crew SCUFFED_RESTORE_VOLUME_PREFIX=scuffed-drill-guard_ \
    "${SCRIPT_DIR}/test-backup-export-drill.sh" \
    >"${STATE}/nameguard.out" 2>"${STATE}/nameguard.err"; then
    fail "the drill accepted a production container name"
fi
grep -q 'refuses production name scuffed-crew-site-server-1' "${STATE}/nameguard.err" || fail "name guard text missing: $(cat "${STATE}/nameguard.err")"
[[ ! -s "${STATE}/podman-argv" ]] || fail "the name guard invoked podman"

echo "== missing uploads volume fails the backup =="
reset_logs
printf 'uploads-data\n' > "${STATE}/miss-volume"
if "${SCRIPT_DIR}/backup.sh" >"${STATE}/vol.out" 2>"${STATE}/vol.err"; then
    fail "missing uploads-data was accepted"
fi
grep -q 'required volume uploads-data' "${STATE}/vol.err" || fail "missing volume error text: $(cat "${STATE}/vol.err")"
grep -q 'url = "http://healthchecks.example/backup/fail"' "${STATE}/curl-stdin" || fail "missing volume did not ping /fail"
if [[ -s "${STATE}/restic-argv" ]] && grep -q ' backup ' "${STATE}/restic-argv"; then
    fail "missing volume still ran restic backup"
fi

echo "== restic exit 3 is accepted only for surrealdb-data =="
reset_logs
printf '3\n' > "${STATE}/restic-backup-rc"
printf 'error: read %s/sst: input/output error\n' "${STATE}/vols/surrealdb-data" > "${STATE}/restic-backup-err"
"${SCRIPT_DIR}/backup.sh" >"${STATE}/rc3.out" 2>"${STATE}/rc3.err"
grep -q 'exit 3' "${STATE}/rc3.err" || fail "exit 3 was not reported: $(cat "${STATE}/rc3.err")"
grep -q 'surrealdb-data' "${STATE}/rc3.err" || fail "exit 3 did not name surrealdb-data"
reset_logs
printf '3\n' > "${STATE}/restic-backup-rc"
printf 'error: read %s/file: input/output error\n' "${STATE}/vols/uploads-data" > "${STATE}/restic-backup-err"
if "${SCRIPT_DIR}/backup.sh" >"${STATE}/rc3b.out" 2>"${STATE}/rc3b.err"; then
    fail "exit 3 on uploads-data was accepted"
fi
grep -q 'uploads-data' "${STATE}/rc3b.err" || fail "uploads exit 3 text missing: $(cat "${STATE}/rc3b.err")"

echo "== backup env file mode and sourced example =="
# shellcheck source=lib/restic-access.sh
source "${SCRIPT_DIR}/lib/restic-access.sh"
loose="${BASE}/loose.env"
printf 'RESTIC_REPOSITORY=sftp:backup@backup.example:/srv/restic/scuffed-crew\n' > "${loose}"
chmod 644 "${loose}"
if SCUFFED_BACKUP_ENV_FILE="${loose}" apply_backup_env_file >/dev/null 2>&1; then
    fail "mode 644 backup env file was accepted"
fi
tight="${BASE}/tight.env"
printf 'SCUFFED_BACKUP_WDAY=1\n' > "${tight}"
chmod 600 "${tight}"
SCUFFED_BACKUP_ENV_FILE="${tight}" apply_backup_env_file
example="${BASE}/example.env"
sed -E \
    -e 's/^# (RESTIC_REPOSITORY="sftp:scuffed-backup@soot:\/restic")/\1/' \
    -e 's/^# (SFTP_COMMAND="ssh -i)/\1/' \
    "${SCRIPT_DIR}/../deploy/backup.env.example" > "${example}"
sourced="$(bash -c 'set -a; source "$1"; set +a; printf "%s\n%s\n" "$RESTIC_REPOSITORY" "$SFTP_COMMAND"' bash "${example}" 2>"${BASE}/source.err")"
[[ ! -s "${BASE}/source.err" ]] || fail "sourcing the example env printed: $(cat "${BASE}/source.err")"
repo_line="$(printf '%s\n' "${sourced}" | head -1)"
cmd_line="$(printf '%s\n' "${sourced}" | tail -1)"
[[ "${repo_line}" == "sftp:scuffed-backup@soot:/restic" ]] || fail "sourced repository was ${repo_line}"
[[ "${cmd_line}" == ssh\ -i\ /etc/scuffed-crew/backup_ed25519\ *scuffed-backup@soot\ -s\ sftp ]] || fail "sourced SFTP_COMMAND was split: ${cmd_line}"
[[ "${cmd_line}" == *StrictHostKeyChecking=yes* ]] || fail "SFTP_COMMAND is missing StrictHostKeyChecking"
[[ "${cmd_line}" == *ConnectTimeout=30* ]] || fail "SFTP_COMMAND is missing ConnectTimeout"
[[ "${cmd_line}" == *ServerAliveInterval=15* ]] || fail "SFTP_COMMAND is missing ServerAliveInterval"

echo "== running site-server key mismatch fails the restore check =="
reset_logs
printf 'other-key\n' > "${STATE}/container-key"
if "${SCRIPT_DIR}/restore-check.sh" >"${STATE}/key.out" 2>"${STATE}/key.err"; then
    fail "a different running key was accepted"
fi
grep -q 'running site-server encryption key does not match' "${STATE}/key.err" || fail "key mismatch text missing: $(cat "${STATE}/key.err")"
printf 'abc123key\n' > "${STATE}/container-key"

echo "== ambiguous database mount is refused =="
reset_logs
touch "${STATE}/ambiguous-db"
if "${SCRIPT_DIR}/backup.sh" >"${STATE}/amb.out" 2>"${STATE}/amb.err"; then
    fail "two surrealdb mounts were accepted"
fi
grep -q 'mounted more than once' "${STATE}/amb.err" || fail "ambiguous mount text missing: $(cat "${STATE}/amb.err")"
rm -f "${STATE}/ambiguous-db"

echo "== failure ping uses only the check that failed =="
reset_logs
rm -f "${BASE}/backup.ok"
SCUFFED_BACKUP_OK="${BASE}/backup.ok" \
    HEALTHCHECKS_URL=http://healthchecks.example/backup \
    HEALTHCHECKS_RESTORE_URL=http://healthchecks.example/restore \
    "${SCRIPT_DIR}/backup-fail-ping.sh"
grep -q 'url = "http://healthchecks.example/backup/fail"' "${STATE}/curl-stdin" || fail "backup failure did not ping the backup URL"
grep -q 'url = "http://healthchecks.example/restore/fail"' "${STATE}/curl-stdin" && fail "backup failure also pinged the restore URL"
reset_logs
: > "${BASE}/backup.ok"
SCUFFED_BACKUP_OK="${BASE}/backup.ok" \
    HEALTHCHECKS_URL=http://healthchecks.example/backup \
    HEALTHCHECKS_RESTORE_URL=http://healthchecks.example/restore \
    "${SCRIPT_DIR}/backup-fail-ping.sh"
grep -q 'url = "http://healthchecks.example/restore/fail"' "${STATE}/curl-stdin" || fail "restore failure did not ping the restore URL"
grep -q 'url = "http://healthchecks.example/backup/fail"' "${STATE}/curl-stdin" && fail "restore failure also pinged the backup URL"

echo "== a second run does not ping when the lock is held =="
reset_logs
mkdir -p "${BASE}"
exec 8>"${BASE}/stage.lock"
flock -n 8
set +e
"${SCRIPT_DIR}/backup.sh" >"${STATE}/lock.out" 2>"${STATE}/lock.err"
lock_rc=$?
set -e
flock -u 8
[[ "${lock_rc}" -eq 75 ]] || fail "lock conflict exited ${lock_rc}: $(cat "${STATE}/lock.err")"
if grep -q 'healthchecks.example' "${STATE}/curl-stdin" "${STATE}/curl-argv" 2>/dev/null; then
    fail "lock conflict sent a healthchecks ping"
fi
grep -q 'without a healthchecks ping' "${STATE}/lock.err" || fail "lock conflict was not logged"

echo "== a failed backup clears the success marker =="
reset_logs
: > "${BASE}/backup.ok"
printf 'uploads-data\n' > "${STATE}/miss-volume"
if "${SCRIPT_DIR}/backup.sh" >"${STATE}/mark.out" 2>"${STATE}/mark.err"; then
    fail "missing volume was accepted while checking the marker"
fi
[[ ! -f "${BASE}/backup.ok" ]] || fail "backup.ok was not cleared at the start of the failed run"
grep -q 'url = "http://healthchecks.example/backup/fail"' "${STATE}/curl-stdin" || fail "failed backup did not ping the backup URL"

echo "== an unreadable staged file is not accepted with exit 3 =="
reset_logs
printf '3\n' > "${STATE}/restic-backup-rc"
{
    printf 'error: read %s/sst: input/output error\n' "${STATE}/vols/surrealdb-data"
    printf 'error: read %s/export/db.surql: input/output error\n' "${BASE}/stage"
} > "${STATE}/restic-backup-err"
if "${SCRIPT_DIR}/backup.sh" >"${STATE}/stage3.out" 2>"${STATE}/stage3.err"; then
    fail "exit 3 on the staged export was accepted"
fi
[[ ! -e "${BASE}/stage/restic-stderr.txt" ]] || fail "restic stderr was left in the stage dir"

echo "== podman errors are shown =="
reset_logs
touch "${STATE}/podman-inspect-fail"
if "${SCRIPT_DIR}/backup.sh" >"${STATE}/pod.out" 2>"${STATE}/pod.err"; then
    fail "a failed podman inspect was accepted"
fi
grep -q 'podman-boom' "${STATE}/pod.err" || fail "podman stderr was dropped: $(cat "${STATE}/pod.err")"

echo "== a failure before the lock clears the success marker =="
reset_logs
: > "${BASE}/backup.ok"
: > "${BASE}/not-a-dir"
set +e
SCUFFED_BACKUP_LOCK="${BASE}/not-a-dir/lock" \
    "${SCRIPT_DIR}/backup.sh" >"${STATE}/early.out" 2>"${STATE}/early.err"
early_rc=$?
set -e
[[ "${early_rc}" -ne 0 ]] || fail "a lock directory that is a file was accepted: $(cat "${STATE}/early.err")"
[[ ! -f "${BASE}/backup.ok" ]] || fail "backup.ok survived a failure before the lock"
if grep -q 'healthchecks.example' "${STATE}/curl-stdin" "${STATE}/curl-argv" 2>/dev/null; then
    fail "a failure before the lock sent a healthchecks ping"
fi

echo "== an import ERR fails the backup and the throwaway is removed =="
reset_logs
touch "${STATE}/import_err"
if "${SCRIPT_DIR}/backup.sh" >"${STATE}/ierr.out" 2>"${STATE}/ierr.err"; then
    fail "an import ERR was accepted"
fi
grep -q 'throwaway import failed' "${STATE}/ierr.err" || fail "import ERR text missing: $(cat "${STATE}/ierr.err")"
grep -q 'scuffed-backup-count-' "${STATE}/podman-rm" || fail "import ERR did not remove the throwaway"
assert_no_secret_argv "import ERR"
rm -f "${STATE}/import_err"

echo "== a failed count removes the throwaway =="
reset_logs
touch "${STATE}/count_fail"
if "${SCRIPT_DIR}/backup.sh" >"${STATE}/cfail.out" 2>"${STATE}/cfail.err"; then
    fail "a failed count was accepted"
fi
grep -q 'statement failed' "${STATE}/cfail.err" || fail "count failure text missing: $(cat "${STATE}/cfail.err")"
grep -q 'scuffed-backup-count-' "${STATE}/podman-rm" || fail "count failure did not remove the throwaway"
assert_no_secret_argv "count failure"
rm -f "${STATE}/count_fail"

echo "== a truncated export is refused =="
reset_logs
cp "${SCRIPT_DIR}/testdata/surreal-3.2.3-export-truncated.surql" "${STATE}/export.surql"
if "${SCRIPT_DIR}/backup.sh" >"${STATE}/trunc.out" 2>"${STATE}/trunc.err"; then
    fail "truncated export was accepted"
fi
grep -q 'TABLE DATA' "${STATE}/trunc.err" || fail "truncated export text missing: $(cat "${STATE}/trunc.err")"
grep -q ' backup ' "${STATE}/restic-argv" && fail "truncated export ran restic backup"

echo "== a header-only export is refused =="
reset_logs
cp "${SCRIPT_DIR}/testdata/surreal-3.2.3-export-header.surql" "${STATE}/export.surql"
if "${SCRIPT_DIR}/backup.sh" >"${STATE}/header.out" 2>"${STATE}/header.err"; then
    fail "header-only export was accepted"
fi
grep -q 'no tables' "${STATE}/header.err" || fail "header-only text missing: $(cat "${STATE}/header.err")"
grep -q ' backup ' "${STATE}/restic-argv" && fail "header-only export ran restic backup"

echo "== Export task failed in the database log refuses the night =="
reset_logs
touch "${STATE}/export-task-failed"
if "${SCRIPT_DIR}/backup.sh" >"${STATE}/task.out" 2>"${STATE}/task.err"; then
    fail "Export task failed was accepted"
fi
grep -q 'Export task failed' "${STATE}/task.err" || fail "export task text missing: $(cat "${STATE}/task.err")"
grep -q ' backup ' "${STATE}/restic-argv" && fail "export task failure ran restic backup"

echo "== an unreadable database log refuses the export =="
reset_logs
touch "${STATE}/logs-fail"
if "${SCRIPT_DIR}/backup.sh" >"${STATE}/log.out" 2>"${STATE}/log.err"; then
    fail "an unreadable database log was accepted"
fi
grep -q 'could not read logs' "${STATE}/log.err" || fail "log failure text missing: $(cat "${STATE}/log.err")"

echo "== a short Content-Length refuses the export =="
reset_logs
printf '1\n' > "${STATE}/export_content_length"
if "${SCRIPT_DIR}/backup.sh" >"${STATE}/clen.out" 2>"${STATE}/clen.err"; then
    fail "a short Content-Length was accepted"
fi
grep -q 'Content-Length' "${STATE}/clen.err" || fail "content-length text missing: $(cat "${STATE}/clen.err")"

echo "== INFO FOR DB without a tables object fails the throwaway =="
reset_logs
touch "${STATE}/info-no-tables"
if "${SCRIPT_DIR}/backup.sh" >"${STATE}/notables.out" 2>"${STATE}/notables.err"; then
    fail "INFO FOR DB without tables was accepted"
fi
grep -q 'did not return a tables object' "${STATE}/notables.err" || fail "missing tables text: $(cat "${STATE}/notables.err")"
grep -q ' backup ' "${STATE}/restic-argv" && fail "missing tables object ran restic backup"

echo "== live counts that exceed the export fail after one retry =="
reset_logs
printf 'member\t5\nmember_of\t1\nteam\t1\n' > "${STATE}/live-counts"
if "${SCRIPT_DIR}/backup.sh" >"${STATE}/live.out" 2>"${STATE}/live.err"; then
    fail "higher live counts were accepted"
fi
grep -q 'do not match the live database' "${STATE}/live.err" || fail "live mismatch text missing: $(cat "${STATE}/live.err")"
[[ "$(grep -c '/export$' "${STATE}/curl-urls")" -eq 2 ]] || fail "live mismatch did not retry the export once: $(cat "${STATE}/curl-urls")"
grep -q ' backup ' "${STATE}/restic-argv" && fail "live mismatch ran restic backup"

echo "== a leftover throwaway is removed, and a failed rm is not ignored =="
reset_logs
printf 'stale-throwaway-id\n' > "${STATE}/stale-throwaway"
touch "${STATE}/rm-fail"
if "${SCRIPT_DIR}/backup.sh" >"${STATE}/rm.out" 2>"${STATE}/rm.err"; then
    fail "a failed leftover rm was accepted"
fi
grep -q 'could not remove leftover throwaway' "${STATE}/rm.err" || fail "rm failure text missing: $(cat "${STATE}/rm.err")"
grep -q 'stale-throwaway-id' "${STATE}/podman-rm" || fail "leftover throwaway was not removed"

echo "== backup without HEALTHCHECKS_URL runs with no pings =="
assert_no_hc_ping() {
    local label="$1"
    # Only ping_hc writes a url line to curl stdin or passes --retry, so this
    # also catches a ping to an empty or suffix-only URL.
    if grep -q '^url = ' "${STATE}/curl-stdin" || grep -q -- '--retry' "${STATE}/curl-argv"; then
        fail "${label}: sent a healthchecks ping"
    fi
}
assert_one_disabled_line() {
    local label="$1" file="$2"
    [[ "$(grep -c 'monitoring pings are disabled' "${file}")" -eq 1 ]] \
        || fail "${label}: expected one disabled line: $(cat "${file}")"
}
for hc_mode in unset empty; do
    reset_logs
    rc=0
    if [[ "${hc_mode}" == unset ]]; then
        env -u HEALTHCHECKS_URL "${SCRIPT_DIR}/backup.sh" >"${STATE}/nohc.out" 2>"${STATE}/nohc.err" || rc=$?
    else
        HEALTHCHECKS_URL='' "${SCRIPT_DIR}/backup.sh" >"${STATE}/nohc.out" 2>"${STATE}/nohc.err" || rc=$?
    fi
    [[ "${rc}" -eq 0 ]] || fail "backup with ${hc_mode} HEALTHCHECKS_URL exited ${rc}: $(cat "${STATE}/nohc.err")"
    grep -q ' backup ' "${STATE}/restic-argv" || fail "backup with ${hc_mode} HEALTHCHECKS_URL did not run restic backup"
    grep -q 'scuffed-backup-count-' "${STATE}/podman-rm" || fail "backup with ${hc_mode} HEALTHCHECKS_URL did not remove the throwaway"
    assert_no_hc_ping "backup ${hc_mode} URL"
    assert_one_disabled_line "backup ${hc_mode} URL" "${STATE}/nohc.err"
done

echo "== a failed backup without HEALTHCHECKS_URL keeps the exit code and cleans up =="
reset_logs
touch "${STATE}/import_err"
rc_set=0
"${SCRIPT_DIR}/backup.sh" >"${STATE}/hcset.out" 2>"${STATE}/hcset.err" || rc_set=$?
grep -q 'url = "http://healthchecks.example/backup/fail"' "${STATE}/curl-stdin" || fail "failure with the URL set did not ping /fail"
reset_logs
touch "${STATE}/import_err"
rc_unset=0
env -u HEALTHCHECKS_URL "${SCRIPT_DIR}/backup.sh" >"${STATE}/nohc.out" 2>"${STATE}/nohc.err" || rc_unset=$?
[[ "${rc_set}" -ne 0 ]] || fail "forced backup failure exited 0 with the URL set"
[[ "${rc_unset}" -eq "${rc_set}" ]] || fail "backup failure exit code changed without the URL: ${rc_unset} vs ${rc_set}"
grep -q 'throwaway import failed' "${STATE}/nohc.err" || fail "unset URL failure text missing: $(cat "${STATE}/nohc.err")"
grep -q 'scuffed-backup-count-' "${STATE}/podman-rm" || fail "failure without the URL did not remove the throwaway"
[[ ! -e "${SCUFFED_BACKUP_STAGE}/export" ]] || fail "failure without the URL left the export stage"
assert_no_hc_ping "backup failure, unset URL"
assert_one_disabled_line "backup failure, unset URL" "${STATE}/nohc.err"
rm -f "${STATE}/import_err"

echo "== restore check without HEALTHCHECKS_RESTORE_URL runs with no pings =="
reset_logs
rm -rf "${STATE}/snap"
mkdir -p "${STATE}/snap"
cp "${STATE}/export.surql" "${STATE}/snap/scuffed_crew_main.surql"
python3 -B - "${STATE}/snap/manifest.json" "${STATE}/snap/scuffed_crew_main.surql" <<'PY'
import hashlib, json, sys
doc = {
    "surrealdb_image": "docker.io/surrealdb/surrealdb:v3.2.3",
    "surrealdb_image_tag": "v3.2.3",
    "namespace": "scuffed_crew",
    "database": "main",
    "generated_at": "2026-12-07T03:00:00+01:00",
    "export_sha256": hashlib.sha256(open(sys.argv[2], "rb").read()).hexdigest(),
    "tables": {"member": 2, "member_of": 1, "team": 1},
}
with open(sys.argv[1], "w", encoding="utf-8") as fh:
    json.dump(doc, fh)
    fh.write("\n")
PY
stage_secrets_for_backup "${STATE}/snap" "${BASE}/secrets.env"
printf 'member\t2\nmember_of\t1\nteam\t1\n' > "${STATE}/counts"
for hc_mode in unset empty; do
    reset_logs
    rc=0
    if [[ "${hc_mode}" == unset ]]; then
        env -u HEALTHCHECKS_RESTORE_URL "${SCRIPT_DIR}/restore-check.sh" >"${STATE}/nohc.out" 2>"${STATE}/nohc.err" || rc=$?
    else
        HEALTHCHECKS_RESTORE_URL='' "${SCRIPT_DIR}/restore-check.sh" >"${STATE}/nohc.out" 2>"${STATE}/nohc.err" || rc=$?
    fi
    [[ "${rc}" -eq 0 ]] || fail "restore check with ${hc_mode} URL exited ${rc}: $(cat "${STATE}/nohc.err")"
    grep -q 'row counts match the manifest' "${STATE}/nohc.out" || fail "restore check with ${hc_mode} URL did not match counts"
    grep -q 'scuffed-restore-check-' "${STATE}/podman-rm" || fail "restore check with ${hc_mode} URL did not remove the throwaway"
    assert_no_hc_ping "restore check ${hc_mode} URL"
    assert_one_disabled_line "restore check ${hc_mode} URL" "${STATE}/nohc.err"
    assert_clean_tmp
done

echo "== a failed restore check without HEALTHCHECKS_RESTORE_URL keeps the exit code and cleans up =="
reset_logs
touch "${STATE}/import_fail"
rc_set=0
"${SCRIPT_DIR}/restore-check.sh" >"${STATE}/hcset.out" 2>"${STATE}/hcset.err" || rc_set=$?
grep -q 'url = "http://healthchecks.example/restore/fail"' "${STATE}/curl-stdin" || fail "restore failure with the URL set did not ping /fail"
reset_logs
touch "${STATE}/import_fail"
rc_unset=0
env -u HEALTHCHECKS_RESTORE_URL "${SCRIPT_DIR}/restore-check.sh" >"${STATE}/nohc.out" 2>"${STATE}/nohc.err" || rc_unset=$?
[[ "${rc_set}" -ne 0 ]] || fail "forced restore failure exited 0 with the URL set"
[[ "${rc_unset}" -eq "${rc_set}" ]] || fail "restore failure exit code changed without the URL: ${rc_unset} vs ${rc_set}"
grep -q 'throwaway import failed' "${STATE}/nohc.err" || fail "unset URL restore failure text missing: $(cat "${STATE}/nohc.err")"
grep -q 'scuffed-restore-check-' "${STATE}/podman-rm" || fail "restore failure without the URL did not remove the throwaway"
assert_no_hc_ping "restore failure, unset URL"
assert_one_disabled_line "restore failure, unset URL" "${STATE}/nohc.err"
assert_clean_tmp
rm -f "${STATE}/import_fail"

echo "== a ping URL only in the env file pings like one in the environment =="
hc_env="${BASE}/hc-only.env"
printf 'HEALTHCHECKS_URL=http://healthchecks.example/backup\nHEALTHCHECKS_RESTORE_URL=http://healthchecks.example/restore\n' > "${hc_env}"
chmod 600 "${hc_env}"
reset_logs
env -u HEALTHCHECKS_RESTORE_URL SCUFFED_BACKUP_ENV_FILE="${hc_env}" "${SCRIPT_DIR}/restore-check.sh" >"${STATE}/hcenv.out" 2>"${STATE}/hcenv.err" \
    || fail "restore check with the URL only in the env file failed: $(cat "${STATE}/hcenv.err")"
grep -q 'url = "http://healthchecks.example/restore/start"' "${STATE}/curl-stdin" || fail "restore check env-file URL did not ping /start"
grep -qx 'url = "http://healthchecks.example/restore"' "${STATE}/curl-stdin" || fail "restore check env-file URL did not ping success"
if grep -q 'monitoring pings are disabled' "${STATE}/hcenv.err"; then fail "restore check env-file URL logged pings disabled"; fi
reset_logs
env -u HEALTHCHECKS_URL SCUFFED_BACKUP_ENV_FILE="${hc_env}" "${SCRIPT_DIR}/backup.sh" >"${STATE}/hcenv.out" 2>"${STATE}/hcenv.err" \
    || fail "backup with the URL only in the env file failed: $(cat "${STATE}/hcenv.err")"
grep -q 'url = "http://healthchecks.example/backup/start"' "${STATE}/curl-stdin" || fail "backup env-file URL did not ping /start"
grep -qx 'url = "http://healthchecks.example/backup"' "${STATE}/curl-stdin" || fail "backup env-file URL did not ping success"
if grep -q 'monitoring pings are disabled' "${STATE}/hcenv.err"; then fail "backup env-file URL logged pings disabled"; fi

echo "== a failed run with the ping URL only in the env file pings /fail and cleans up =="
reset_logs
touch "${STATE}/import_fail"
rc=0
env -u HEALTHCHECKS_RESTORE_URL SCUFFED_BACKUP_ENV_FILE="${hc_env}" "${SCRIPT_DIR}/restore-check.sh" >"${STATE}/hcenv.out" 2>"${STATE}/hcenv.err" || rc=$?
[[ "${rc}" -ne 0 ]] || fail "forced restore failure with the env-file URL exited 0"
grep -q 'url = "http://healthchecks.example/restore/fail"' "${STATE}/curl-stdin" || fail "restore failure with the env-file URL did not ping /fail"
grep -q 'scuffed-restore-check-' "${STATE}/podman-rm" || fail "restore failure with the env-file URL did not remove the throwaway"
assert_clean_tmp
rm -f "${STATE}/import_fail"
reset_logs
touch "${STATE}/import_err"
rc=0
env -u HEALTHCHECKS_URL SCUFFED_BACKUP_ENV_FILE="${hc_env}" "${SCRIPT_DIR}/backup.sh" >"${STATE}/hcenv.out" 2>"${STATE}/hcenv.err" || rc=$?
[[ "${rc}" -ne 0 ]] || fail "forced backup failure with the env-file URL exited 0"
grep -q 'url = "http://healthchecks.example/backup/fail"' "${STATE}/curl-stdin" || fail "backup failure with the env-file URL did not ping /fail"
grep -q 'scuffed-backup-count-' "${STATE}/podman-rm" || fail "backup failure with the env-file URL did not remove the throwaway"
[[ ! -e "${SCUFFED_BACKUP_STAGE}/export" ]] || fail "backup failure with the env-file URL left the export stage"
rm -f "${STATE}/import_err"

echo "== the OnFailure ping sends nothing without the URLs =="
for marker in absent present; do
    for hc_mode in unset empty; do
        reset_logs
        if [[ "${marker}" == present ]]; then : > "${BASE}/backup.ok"; else rm -f "${BASE}/backup.ok"; fi
        if [[ "${hc_mode}" == unset ]]; then
            env -u HEALTHCHECKS_URL -u HEALTHCHECKS_RESTORE_URL SCUFFED_BACKUP_OK="${BASE}/backup.ok" \
                "${SCRIPT_DIR}/backup-fail-ping.sh" || fail "fail ping with ${hc_mode} URLs exited nonzero (marker ${marker})"
        else
            HEALTHCHECKS_URL='' HEALTHCHECKS_RESTORE_URL='' SCUFFED_BACKUP_OK="${BASE}/backup.ok" \
                "${SCRIPT_DIR}/backup-fail-ping.sh" || fail "fail ping with ${hc_mode} URLs exited nonzero (marker ${marker})"
        fi
        if grep -q '^url = ' "${STATE}/curl-stdin" || grep -q -- '--retry' "${STATE}/curl-argv"; then
            fail "fail ping with ${hc_mode} URLs sent a ping (marker ${marker})"
        fi
    done
done
rm -f "${BASE}/backup.ok"

echo "== the count container uses the running database image and the memory override =="
reset_logs
printf '%s\n' 'registry.example/scuffed/count:live' > "${STATE}/image-ref"
SCUFFED_THROWAWAY_MEMORY=3g "${SCRIPT_DIR}/backup.sh" >"${STATE}/img.out" 2>"${STATE}/img.err" \
    || fail "backup with a live image override failed: $(cat "${STATE}/img.err")"
python3 -B - "${STATE}/snap/manifest.json" "${STATE}/podman-argv" <<'PY'
import json, shlex, sys
doc = json.load(open(sys.argv[1], encoding="utf-8"))
want = "registry.example/scuffed/count:live"
if doc["surrealdb_image"] != want:
    sys.exit(f"manifest image {doc['surrealdb_image']}")
if doc["surrealdb_image_tag"] != "live":
    sys.exit(f"manifest tag {doc['surrealdb_image_tag']}")
runs = []
for line in open(sys.argv[2], encoding="utf-8"):
    line = line.strip()
    if not line.startswith("podman run "):
        continue
    argv = shlex.split(line)
    if len(argv) >= 2 and argv[1] == "run":
        runs.append(argv)
if len(runs) != 1:
    sys.exit(f"expected one podman run, got {len(runs)}")
argv = runs[0]
start = argv.index("start")
image = argv[start - 1]
if image != want:
    sys.exit(f"throwaway image {image} is not the running database image")
pinned = "docker.io/surrealdb/surrealdb:v3.2.3"
if image == pinned:
    sys.exit("throwaway stayed on the pinned 3.2.3 image")
mem = argv[argv.index("--memory") + 1]
swap = argv[argv.index("--memory-swap") + 1]
if mem != "3g" or swap != "3g":
    sys.exit(f"memory override mem={mem} swap={swap}")
if "127.0.0.1::8000" not in argv:
    sys.exit("published port is not 127.0.0.1")
PY

echo "== a bad memory cap is refused before the throwaway starts =="
reset_logs
if SCUFFED_THROWAWAY_MEMORY=nope "${SCRIPT_DIR}/backup.sh" >"${STATE}/badmem.out" 2>"${STATE}/badmem.err"; then
    fail "a bad memory cap was accepted"
fi
grep -q 'SCUFFED_THROWAWAY_MEMORY' "${STATE}/badmem.err" || fail "bad memory text missing: $(cat "${STATE}/badmem.err")"
python3 -B - "${STATE}/podman-argv" <<'PY'
import shlex, sys
for line in open(sys.argv[1], encoding="utf-8"):
    line = line.strip()
    if not line.startswith("podman run "):
        continue
    argv = shlex.split(line)
    if len(argv) >= 2 and argv[1] == "run":
        sys.exit("bad memory cap still started a throwaway")
PY

echo "== an OOM-killed throwaway names the memory cap =="
reset_logs
touch "${STATE}/version-fail" "${STATE}/oom-killed"
if timeout 20 "${SCRIPT_DIR}/backup.sh" >"${STATE}/oom.out" 2>"${STATE}/oom.err"; then
    fail "an OOM-killed throwaway was accepted"
fi
grep -q 'hit its memory cap' "${STATE}/oom.err" || fail "OOM text missing: $(cat "${STATE}/oom.err")"
grep -q 'SCUFFED_THROWAWAY_MEMORY' "${STATE}/oom.err" || fail "OOM text does not name the env var: $(cat "${STATE}/oom.err")"
grep -q 'scuffed-backup-count-' "${STATE}/podman-rm" || fail "OOM did not remove the throwaway"
version_hits="$(grep -c '/version$' "${STATE}/curl-urls" || true)"
[[ "${version_hits}" -le 2 ]] || fail "OOM readiness retried too many times (${version_hits})"

echo "== an OOM during import names the memory cap =="
reset_logs
touch "${STATE}/import_fail" "${STATE}/oom-killed"
if "${SCRIPT_DIR}/backup.sh" >"${STATE}/oomimp.out" 2>"${STATE}/oomimp.err"; then
    fail "an import OOM was accepted"
fi
grep -q 'hit its memory cap' "${STATE}/oomimp.err" || fail "import OOM text missing: $(cat "${STATE}/oomimp.err")"
grep -q 'Raise SCUFFED_THROWAWAY_MEMORY' "${STATE}/oomimp.err" || fail "import OOM does not say how to raise the cap: $(cat "${STATE}/oomimp.err")"
grep -q 'scuffed-backup-count-' "${STATE}/podman-rm" || fail "import OOM did not remove the throwaway"

echo "ok: backup and restore-check"
