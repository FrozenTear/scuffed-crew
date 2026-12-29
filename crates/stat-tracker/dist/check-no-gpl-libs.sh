#!/usr/bin/env bash
# Fail if a bundled library directory contains libjbig, libgomp, or another
# soname outside the allowlist. Used by the stat-tracker release workflow.
#
# Usage: check-no-gpl-libs.sh <lib-dir> [--require ocr|gui]
set -euo pipefail

script_dir="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
# Each allowed soname must have a non-empty license file here. Tests can
# point this at another tree to prove a missing notice fails the check.
NOTICES="${SST_LICENSE_NOTICES:-${script_dir}/third-party}"

dir="${1:?usage: check-no-gpl-libs.sh <lib-dir> [--require ocr|gui]}"
require=""
if [[ "${2:-}" == "--require" ]]; then
    require="${3:?--require needs ocr or gui}"
fi

[[ -d "${dir}" ]] || {
    echo "not a directory: ${dir}" >&2
    exit 1
}

fail() {
    echo "check-no-gpl-libs: $*" >&2
    exit 1
}

# Relative path of the license text for one bundled soname.
notice_for() {
    case "$1" in
        libtesseract.so.5*) printf '%s\n' native/tesseract-5.5.3-LICENSE ;;
        liblept.so.5*) printf '%s\n' native/leptonica-1.82.0-license.txt ;;
        libpng16.so.16*) printf '%s\n' native/libpng-1.6.37-LICENSE ;;
        libxdo.so.3*) printf '%s\n' native/xdotool-3.20160805.1-COPYRIGHT ;;
        libbsd.so.0*) printf '%s\n' native/libbsd-0.11.5-copyright ;;
        libmd.so.0*) printf '%s\n' native/libmd-1.0.4-copyright ;;
        libxcb.so.1*|libxcb-randr.so.0*) printf '%s\n' native/libxcb-1.14-copyright ;;
        libXau.so.6*) printf '%s\n' native/libxau-1.0.9-copyright ;;
        libXdmcp.so.6*) printf '%s\n' native/libxdmcp-1.1.3-copyright ;;
        libexpat.so.1*) printf '%s\n' native/libexpat-2.4.7-copyright ;;
        libffi.so.8*) printf '%s\n' native/libffi-3.4.2-copyright ;;
        *) return 1 ;;
    esac
}

# A missing readelf used to skip the NEEDED checks and still exit 0.
if ! command -v readelf >/dev/null 2>&1; then
    fail "readelf is required to read NEEDED entries"
fi

# dotglob: a hidden name such as .libjbig.so.0 is still a bundled library.
shopt -s nullglob dotglob
files=("${dir}"/*)
shopt -u nullglob dotglob
[[ ${#files[@]} -gt 0 ]] || fail "no libraries in ${dir}"

allowed_ocr='^(libtesseract\.so\.5(\..*)?|liblept\.so\.5(\..*)?|libpng16\.so\.16(\..*)?|libxcb\.so\.1(\..*)?|libxcb-randr\.so\.0(\..*)?|libXau\.so\.6(\..*)?|libXdmcp\.so\.6(\..*)?|libexpat\.so\.1(\..*)?|libffi\.so\.8(\..*)?|libbsd\.so\.0(\..*)?|libmd\.so\.0(\..*)?)$'
allowed_gui='^(libxdo\.so\.3(\..*)?|libbsd\.so\.0(\..*)?|libmd\.so\.0(\..*)?)$'
case "${require}" in
    ocr) allow="${allowed_ocr}" ;;
    gui) allow="${allowed_gui}" ;;
    "") allow="${allowed_ocr}|${allowed_gui}" ;;
    *) fail "unknown --require ${require}" ;;
esac

saw_tess=0
saw_lept=0
saw_png=0
saw_xdo=0

for path in "${files[@]}"; do
    base="$(basename "${path}")"
    # One leading dot still names the soname: `.libjbig.so.0` is libjbig.
    denied="${base#.}"
    case "${denied}" in
        libjbig*|libgomp*|libtiff*|libjpeg*|libwebp*|libgif*|libopenjp*|libdeflate*|liblzma*|libzstd*)
            fail "refusing to ship ${base}"
            ;;
    esac
    if ! [[ "${base}" =~ ${allow} ]]; then
        fail "soname ${base} is not on the allowlist"
    fi
    rel="$(notice_for "${base}")" || fail "no license notice mapped for ${base}"
    [[ -s "${NOTICES}/${rel}" ]] || fail "license notice missing for ${base}: ${rel}"
    case "${base}" in
        libtesseract.so.5*) saw_tess=1 ;;
        liblept.so.5*) saw_lept=1 ;;
        libpng16.so.16*) saw_png=1 ;;
        libxdo.so.3*) saw_xdo=1 ;;
    esac
    if [[ ! -f "${path}" ]]; then
        fail "${base} is not a regular file"
    fi
    # A non-ELF file used to skip the NEEDED check and still pass.
    if ! readelf -d "${path}" >/dev/null 2>&1; then
        fail "${base} is not an ELF file"
    fi
    needed="$(readelf -d "${path}" | awk -F'[][]' '/NEEDED/ {print $2}')"
    # grep -q in a pipeline can SIGPIPE the writer under pipefail and fail
    # open on a long NEEDED list. Match the captured list in this shell.
    if [[ "${needed}" =~ libjbig|libgomp|libtiff|libjpeg|libwebp|libgif|libopenjp ]]; then
        fail "${base} NEEDED a library we do not ship"
    fi
    if [[ "${base}" == liblept.so.5* ]]; then
        while IFS= read -r name; do
            [[ -n "${name}" ]] || continue
            case "${name}" in
                libpng16.so.16|libz.so.1|libm.so.6|libc.so.6) ;;
                *) fail "liblept NEEDED ${name}" ;;
            esac
        done <<< "${needed}"
    fi
done

case "${require}" in
    ocr)
        [[ "${saw_tess}" -eq 1 && "${saw_lept}" -eq 1 && "${saw_png}" -eq 1 ]] || \
            fail "ocr bundle is missing libtesseract, liblept or libpng"
        ;;
    gui)
        [[ "${saw_xdo}" -eq 1 ]] || fail "gui bundle is missing libxdo"
        ;;
    "")
        # No flag used to accept the merged allowlist, so a GUI-only
        # directory exited 0. That directory is not an OCR check.
        if [[ "${saw_tess}" -eq 0 && "${saw_lept}" -eq 0 && "${saw_png}" -eq 0 ]]; then
            fail "no --require was given and ${dir} has no OCR libraries; pass --require gui to check a GUI bundle"
        fi
        ;;
esac

echo "bundled libraries in ${dir} are on the allowlist"
