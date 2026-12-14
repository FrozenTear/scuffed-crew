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
NAME="cargo-about-${VER}-x86_64-unknown-linux-musl"
URL="${CARGO_ABOUT_URL:-https://github.com/EmbarkStudios/cargo-about/releases/download/${VER}/${NAME}.tar.gz}"
DEST="${CARGO_ABOUT_DEST:-${RUNNER_TEMP:-/tmp}/cargo-about-${VER}}"

if [[ -x "${DEST}/cargo-about" ]]; then
    printf '%s\n' "${DEST}"
    exit 0
fi

mkdir -p "${DEST}"
tarball="${DEST}/cargo-about.tar.gz"
curl -fsSL --retry 3 --connect-timeout 30 --max-time 180 -o "${tarball}" "${URL}"
# sha256sum prints "<file>: OK" on stdout. Callers capture this script's
# stdout as a directory for PATH, so the check must not write there.
echo "${SHA}  ${tarball}" | sha256sum -c --quiet - >&2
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
printf '%s\n' "${DEST}"
