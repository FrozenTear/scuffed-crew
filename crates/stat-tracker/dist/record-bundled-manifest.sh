#!/usr/bin/env bash
# Turn a soname/original-path list into a manifest with dpkg identity.
# Lines in the source list are "soname<TAB>absolute-path" (the path ldd
# printed, before patchelf). A path dpkg does not own is built-from-source.
#
# Usage: record-bundled-manifest.sh <source-list> <outfile>
set -euo pipefail

# dpkg -S on the ldd path, then the canonical path, then the other
# merged-/usr spelling (/lib vs /usr/lib). "no path found" means the path
# is not owned. Any other dpkg error stops the script: it must not be
# recorded as built-from-source.
dpkg_owner_line() {
    local path="$1" err line rc=0
    err="$(mktemp)"
    line="$(dpkg -S -- "${path}" 2>"${err}")" || rc=$?
    if [[ "${rc}" -eq 0 ]]; then
        rm -f "${err}"
        printf '%s\n' "${line%%$'\n'*}"
        return 0
    fi
    if grep -q 'no path found' "${err}"; then
        rm -f "${err}"
        return 1
    fi
    echo "dpkg -S failed for ${path} (exit ${rc}): $(cat "${err}")" >&2
    rm -f "${err}"
    return 2
}

dpkg_path_candidates() {
    local path="$1" cand canon
    local -a cands=() extra=()
    cands+=("${path}")
    if canon="$(readlink -f -- "${path}" 2>/dev/null)" && [[ -n "${canon}" && "${canon}" != "${path}" ]]; then
        cands+=("${canon}")
    fi
    for cand in "${cands[@]}"; do
        case "${cand}" in
            /usr/lib/*) extra+=("/lib/${cand#/usr/lib/}") ;;
            /usr/lib64/*) extra+=("/lib64/${cand#/usr/lib64/}") ;;
            /lib/*) extra+=("/usr/lib/${cand#/lib/}") ;;
            /lib64/*) extra+=("/usr/lib64/${cand#/lib64/}") ;;
        esac
    done
    cands+=("${extra[@]}")
    printf '%s\n' "${cands[@]}"
}

owner_for_path() {
    local path="$1" cand line rc seen=" "
    local -a cands=()
    mapfile -t cands < <(dpkg_path_candidates "${path}")
    for cand in "${cands[@]}"; do
        [[ "${seen}" == *" ${cand} "* ]] && continue
        seen="${seen}${cand} "
        rc=0
        line="$(dpkg_owner_line "${cand}")" || rc=$?
        if [[ "${rc}" -eq 0 ]]; then
            printf '%s\n' "${line}"
            return 0
        fi
        if [[ "${rc}" -eq 2 ]]; then
            return 2
        fi
    done
    return 1
}

# Tests source this file for dpkg_path_candidates. Running it records a manifest.
if [[ "${BASH_SOURCE[0]}" != "$0" ]]; then
    return 0
fi

list="${1:?usage: record-bundled-manifest.sh <source-list> <outfile>}"
out="${2:?usage: record-bundled-manifest.sh <source-list> <outfile>}"
[[ -f "${list}" ]] || {
    echo "missing source list ${list}" >&2
    exit 1
}

mkdir -p "$(dirname "${out}")"
{
    printf 'soname\tpath\tpackage\tversion\tsource_package\tsource_version\n'
    while IFS=$'\t' read -r base path; do
        [[ -n "${base}" ]] || continue
        pkg="built-from-source"
        ver="-"
        spkg="-"
        sver="-"
        if command -v dpkg >/dev/null 2>&1 && [[ -e "${path}" ]]; then
            rc=0
            owner_line="$(owner_for_path "${path}")" || rc=$?
            if [[ "${rc}" -eq 2 ]]; then
                exit 1
            fi
            if [[ "${rc}" -eq 0 ]]; then
                owner="${owner_line%%:*}"
                if [[ -n "${owner}" && "${owner}" != *'no path found'* ]]; then
                    pkg="${owner}"
                    qerr="$(mktemp)"
                    qrc=0
                    ident="$(dpkg-query -W -f='${Version}\t${source:Package}\t${source:Version}\n' "${pkg}" 2>"${qerr}")" || qrc=$?
                    if [[ "${qrc}" -ne 0 || -z "${ident}" ]]; then
                        echo "dpkg-query failed for ${pkg} (exit ${qrc}): $(cat "${qerr}")" >&2
                        rm -f "${qerr}"
                        exit 1
                    fi
                    rm -f "${qerr}"
                    ver="${ident%%$'\t'*}"
                    rest="${ident#*$'\t'}"
                    spkg="${rest%%$'\t'*}"
                    sver="${rest#*$'\t'}"
                fi
            fi
        fi
        printf '%s\t%s\t%s\t%s\t%s\t%s\n' "${base}" "${path}" "${pkg}" "${ver}" "${spkg}" "${sver}"
    done < "${list}"
} > "${out}"
echo "wrote ${out}"
