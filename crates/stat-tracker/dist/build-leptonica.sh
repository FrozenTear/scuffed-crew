#!/usr/bin/env bash
# Build Leptonica 1.82.0 with PNG and zlib only.
#
# Ubuntu's liblept links libtiff, and Ubuntu's libtiff links JBIG-KIT
# (libjbig, GPL-2.0-or-later). The daemon never calls those codecs. This
# prefix keeps SONAME liblept.so.5 and does not NEEDED libtiff or libjbig.
#
# Usage: build-leptonica.sh
# Env:
#   LEPTONICA_PREFIX   default $TESSERACT_PREFIX or $HOME/.local/leptonica-1.82.0
#   LEPTONICA_SHA256   default the pinned 1.82.0 tarball hash
#   LEPTONICA_SRC_URL  default the GitHub release (same bytes as leptonica.org)
#   LEPTONICA_BUILD_JOBS  default 2
set -euo pipefail

TAG="1.82.0"
PREFIX="${LEPTONICA_PREFIX:-${TESSERACT_PREFIX:-$HOME/.local/leptonica-${TAG}}}"
SHA256="${LEPTONICA_SHA256:-155302ee914668c27b6fe3ca9ff2da63b245f6d62f3061c8f27563774b8ae2d6}"
URL="${LEPTONICA_SRC_URL:-https://github.com/DanBloomberg/leptonica/releases/download/${TAG}/leptonica-${TAG}.tar.gz}"
JOBS="${LEPTONICA_BUILD_JOBS:-2}"
STAMP="${PREFIX}/lib/liblept.png-only"
script_dir="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
pinned="${script_dir}/third-party/native/leptonica-1.82.0-license.txt"
installed_license="${PREFIX}/share/leptonica/leptonica-license.txt"

assert_vendored_license() {
    local upstream="$1"
    cmp -s "${upstream}" "${pinned}" || {
        echo "upstream leptonica-license.txt does not match the vendored copy" >&2
        exit 1
    }
}

# Cache hits never reach the unpack below. Download the pinned tarball
# just far enough to compare its license with the vendored file.
fetch_upstream_license() {
    local work tarball src
    work="$(mktemp -d)"
    tarball="${work}/leptonica.tar.gz"
    curl -fsSL --retry 3 --connect-timeout 30 --max-time 300 -o "${tarball}" "${URL}"
    echo "${SHA256}  ${tarball}" | sha256sum -c -
    tar -xzf "${tarball}" -C "${work}"
    src="${work}/leptonica-${TAG}/leptonica-license.txt"
    [[ -f "${src}" ]] || {
        echo "tarball has no leptonica-license.txt" >&2
        rm -rf "${work}"
        exit 1
    }
    assert_vendored_license "${src}"
    rm -rf "${work}"
}

verify_install() {
    local lib needed ok
    lib="${PREFIX}/lib/liblept.so.5"
    [[ -e "${lib}" && -f "${STAMP}" ]] || {
        echo "missing PNG-only Leptonica at ${PREFIX}" >&2
        exit 1
    }
    local soname
    soname="$(readelf -d "${lib}" | awk -F'[][]' '/SONAME/ {print $2; exit}')"
    [[ "${soname}" == "liblept.so.5" ]] || {
        echo "Leptonica SONAME is ${soname:-<none>}, want liblept.so.5" >&2
        exit 1
    }
    needed="$(readelf -d "${lib}" | awk -F'[][]' '/NEEDED/ {print $2}')"
    ok=1
    while IFS= read -r name; do
        [[ -n "${name}" ]] || continue
        case "${name}" in
            libpng16.so.16|libz.so.1|libm.so.6|libc.so.6) ;;
            *)
                echo "Leptonica NEEDED ${name}, want only libpng16, libz, libm, libc" >&2
                ok=0
                ;;
        esac
    done <<< "${needed}"
    [[ "${ok}" -eq 1 ]] || exit 1
    printf '%s\n' "${needed}" | grep -qx 'libpng16.so.16' || {
        echo "Leptonica did not link libpng" >&2
        exit 1
    }
    if printf '%s\n' "${needed}" | grep -E 'libtiff|libjbig|libjpeg|libwebp|libgif|libopenjp'; then
        echo "Leptonica still links an image codec we refuse to ship" >&2
        exit 1
    fi
    [[ -s "${installed_license}" ]] || {
        echo "installed leptonica license text is missing: ${installed_license}" >&2
        exit 1
    }
    cmp -s "${installed_license}" "${pinned}" || {
        echo "installed leptonica license does not match the vendored copy" >&2
        exit 1
    }
    echo "Leptonica ${TAG} at ${PREFIX} (SONAME ${soname}, PNG and zlib only)"
}

if [[ -f "${STAMP}" && -e "${PREFIX}/lib/liblept.so.5" ]]; then
    echo "Leptonica ${TAG} already installed at ${PREFIX}"
    fetch_upstream_license
    verify_install
    exit 0
fi

workdir="$(mktemp -d)"
trap 'rm -rf "${workdir}"' EXIT
tarball="${workdir}/leptonica.tar.gz"
curl -fsSL --retry 3 --connect-timeout 30 --max-time 300 -o "${tarball}" "${URL}"
echo "${SHA256}  ${tarball}" | sha256sum -c -
tar -xzf "${tarball}" -C "${workdir}"
src="${workdir}/leptonica-${TAG}"
[[ -f "${src}/configure" && -f "${src}/leptonica-license.txt" ]] || {
    echo "tarball is not Leptonica ${TAG}" >&2
    exit 1
}
assert_vendored_license "${src}/leptonica-license.txt"

cd "${src}"
./configure \
    --prefix="${PREFIX}" \
    --libdir="${PREFIX}/lib" \
    --disable-static \
    --disable-programs \
    --with-zlib \
    --with-libpng \
    --without-jpeg \
    --without-giflib \
    --without-libtiff \
    --without-libwebp \
    --without-libwebpmux \
    --without-libopenjpeg
make -j"${JOBS}"
make install
install -d "${PREFIX}/share/leptonica"
install -m644 "${src}/leptonica-license.txt" "${PREFIX}/share/leptonica/leptonica-license.txt"
: > "${STAMP}"
verify_install
