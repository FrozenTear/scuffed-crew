#!/usr/bin/env bash
# Download the pinned cargo-about binary used to generate Rust notices.
# Prints the install directory on stdout. The caller puts it on PATH.
#
# Env:
#   CARGO_ABOUT_VERSION  default 0.9.3
#   CARGO_ABOUT_SHA256   default the x86_64-unknown-linux-musl tarball hash
#   CARGO_ABOUT_URL      default the GitHub release asset
set -euo pipefail

VER="${CARGO_ABOUT_VERSION:-0.9.3}"
SHA="${CARGO_ABOUT_SHA256:-3ad1e94ea1e63d69d1961f4fb15ccbbe9575d906111f96d2cb4dce6df48f71b4}"
# sha256 of the cargo-about binary inside that tarball, not of the tarball.
# A cached file at the default DEST (/tmp/cargo-about-0.9.3 off CI) is
# trusted only when this matches. --status keeps the OK line off stdout.
BIN_SHA="${CARGO_ABOUT_BIN_SHA256:-e902609296601f873c08ca912acea0c37b375128ea3940eb307a76080afb8211}"
NAME="cargo-about-${VER}-x86_64-unknown-linux-musl"
URL="${CARGO_ABOUT_URL:-https://github.com/EmbarkStudios/cargo-about/releases/download/${VER}/${NAME}.tar.gz}"
DEST="${CARGO_ABOUT_DEST:-${RUNNER_TEMP:-/tmp}/cargo-about-${VER}}"

binary_hash_ok() {
    [[ -f "${DEST}/cargo-about" && -x "${DEST}/cargo-about" ]] || return 1
    echo "${BIN_SHA}  ${DEST}/cargo-about" | sha256sum -c --status -
}

if binary_hash_ok; then
    printf '%s\n' "${DEST}"
    exit 0
fi

rm -rf "${DEST}"
mkdir -p "${DEST}"
tarball="${DEST}/cargo-about.tar.gz"
curl -fsSL --retry 3 --connect-timeout 30 --max-time 180 -o "${tarball}" "${URL}"
# sha256sum must not write the OK line to stdout. Callers capture this
# script's stdout as a directory for PATH.
if ! echo "${SHA}  ${tarball}" | sha256sum -c --status -; then
    echo "cargo-about tarball hash mismatch: ${tarball}" >&2
    exit 1
fi
tar -xzf "${tarball}" -C "${DEST}"
[[ -x "${DEST}/cargo-about" ]] || {
    # Some archives nest one directory.
    found="$(find "${DEST}" -type f -name cargo-about | head -n 1)"
    [[ -n "${found}" ]] || {
        echo "cargo-about binary missing from ${URL}" >&2
        exit 1
    }
    install -m755 "${found}" "${DEST}/cargo-about"
}
if ! binary_hash_ok; then
    echo "cached cargo-about at ${DEST}/cargo-about does not match the pinned binary hash" >&2
    exit 1
fi
printf '%s\n' "${DEST}"
