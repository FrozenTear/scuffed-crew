#!/usr/bin/env bash
# Turn a soname/original-path list into a manifest with dpkg identity.
# Lines in the source list are "soname<TAB>absolute-path" (the path ldd
# printed, before patchelf). A path dpkg does not own is built-from-source.
#
# Usage: record-bundled-manifest.sh <source-list> <outfile>
set -euo pipefail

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
            owner="$(dpkg -S "${path}" 2>/dev/null | head -n 1 || true)"
            owner="${owner%%:*}"
            if [[ -n "${owner}" && "${owner}" != *'no path found'* ]]; then
                pkg="${owner}"
                ident="$(dpkg-query -W -f='${Version}\t${source:Package}\t${source:Version}\n' "${pkg}" 2>/dev/null || true)"
                ver="${ident%%$'\t'*}"
                rest="${ident#*$'\t'}"
                spkg="${rest%%$'\t'*}"
                sver="${rest#*$'\t'}"
            fi
        fi
        printf '%s\t%s\t%s\t%s\t%s\t%s\n' "${base}" "${path}" "${pkg}" "${ver}" "${spkg}" "${sver}"
    done < "${list}"
} > "${out}"
echo "wrote ${out}"
