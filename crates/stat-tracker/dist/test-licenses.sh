#!/usr/bin/env bash
# Hermetic checks for the license bundle and the GPL soname gate.
set -euo pipefail

DIST="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
fail() { echo "FAIL: $*" >&2; exit 1; }
pass() { echo "PASS: $*"; }

TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT

printf 'rust notices\nBUSL-1.1\nMPL-2.0\n' > "$TMP/rust-notices.txt"
SST_SKIP_CARGO_ABOUT=1 \
    SST_RUST_NOTICES_FILE="$TMP/rust-notices.txt" \
    bash "$DIST/stage-licenses.sh" "$TMP/stage"
LIC="$TMP/stage/share/licenses/scuffed-stat-tracker"
[[ -s "$LIC/THIRD-PARTY-LICENSES" ]] || fail "index missing"
[[ -s "$LIC/extra/LICENSE-SurrealDB-BUSL-1.1" ]] || fail "BUSL missing"
[[ -s "$LIC/extra/MPL-2.0-option-ext-0.2.0.txt" ]] || fail "MPL text missing"
grep -q 'License: unconfirmed' "$LIC/fonts/koverwatch-NOTICE.txt" \
    || fail "koverwatch license was given an id"
grep -q 'does not claim a license' "$LIC/fonts/koverwatch-NOTICE.txt" \
    || fail "koverwatch notice claims a license"
grep -q 'not in the tarball' "$LIC/fonts/koverwatch-NOTICE.txt" \
    || fail "koverwatch notice says the font file ships"
pass "stage-licenses writes the notice tree"

# A forbidden soname fails. A PNG-only shaped name set passes.
mkdir -p "$TMP/bad"
printf 'x\n' > "$TMP/bad/libjbig.so.0"
if bash "$DIST/check-no-gpl-libs.sh" "$TMP/bad" --require ocr; then
    fail "libjbig was accepted"
fi
pass "libjbig is rejected"

mkdir -p "$TMP/gomp"
printf 'x\n' > "$TMP/gomp/libgomp.so.1"
printf 'x\n' > "$TMP/gomp/libtesseract.so.5"
printf 'x\n' > "$TMP/gomp/liblept.so.5"
printf 'x\n' > "$TMP/gomp/libpng16.so.16"
if bash "$DIST/check-no-gpl-libs.sh" "$TMP/gomp" --require ocr; then
    fail "libgomp was accepted"
fi
pass "libgomp is rejected"

mkdir -p "$TMP/ok"
printf 'x\n' > "$TMP/ok/libtesseract.so.5"
printf 'x\n' > "$TMP/ok/liblept.so.5"
printf 'x\n' > "$TMP/ok/libpng16.so.16"
bash "$DIST/check-no-gpl-libs.sh" "$TMP/ok" --require ocr
pass "png-only soname set is accepted"

# The real PNG-only Leptonica build, when this machine has just produced one.
if [[ -e /tmp/qa-947/lept-prefix/lib/liblept.so.5 ]]; then
    mkdir -p "$TMP/real"
    cp -a /tmp/qa-947/lept-prefix/lib/liblept.so.5 "$TMP/real/"
    cp -a /tmp/qa-947/lept-prefix/lib/liblept.so.5.* "$TMP/real/" 2>/dev/null || true
    printf 'x\n' > "$TMP/real/libtesseract.so.5"
    # libpng may be a symlink farm; the gate only needs the soname present
    # beside the real liblept so NEEDED can be read.
    printf 'x\n' > "$TMP/real/libpng16.so.16"
    bash "$DIST/check-no-gpl-libs.sh" "$TMP/real" --require ocr
    pass "built liblept.so.5 NEEDED list has no libjbig"
fi

# Workflow still calls the gate and the license stage, and pins cargo-about.
WF="$(cd "$DIST/../../.." && pwd)/.github/workflows/stat-tracker-release.yml"
grep -q 'check-no-gpl-libs.sh' "$WF" || fail "workflow does not gate GPL sonames"
grep -q 'stage-licenses.sh' "$WF" || fail "workflow does not stage licenses"
grep -q '0.9.3' "$WF" || fail "workflow does not pin cargo-about 0.9.3"
grep -q 'OPENMP_BUILD=OFF' "$DIST/build-tesseract.sh" || fail "OpenMP still on"
grep -q 'build-leptonica.sh' "$DIST/build-tesseract.sh" || fail "tesseract build does not build leptonica"
pass "release scripts drop OpenMP and stage notices"

# install.sh copies the tree and the path list names it.
grep -q 'share/licenses/scuffed-stat-tracker' "$DIST/install.sh" \
    || fail "install.sh does not install licenses"
grep -q 'share/licenses/scuffed-stat-tracker' "$DIST/install-paths.sh" \
    || fail "install path list has no licenses dir"
pass "installer publishes the license tree"

# A bundled soname with no mapped notice file must fail.
mkdir -p "$TMP/nonotice" "$TMP/empty-notices"
printf 'x\n' > "$TMP/nonotice/libpng16.so.16"
if SST_LICENSE_NOTICES="$TMP/empty-notices" \
    bash "$DIST/check-no-gpl-libs.sh" "$TMP/nonotice"; then
    fail "libpng without a notice file was accepted"
fi
pass "allowed soname without a notice is rejected"

mkdir -p "$TMP/gui"
printf 'x\n' > "$TMP/gui/libxdo.so.3"
printf 'x\n' > "$TMP/gui/libbsd.so.0"
printf 'x\n' > "$TMP/gui/libmd.so.0"
bash "$DIST/check-no-gpl-libs.sh" "$TMP/gui" --require gui
grep -q 'Copyright 2024 The Urbanist Project Authors' \
    "$LIC/fonts/urbanist-OFL.txt" || fail "Urbanist copyright missing"
grep -q 'libbsd.so.0' "$LIC/THIRD-PARTY-LICENSES" || fail "libbsd not indexed"
grep -q 'libmd.so.0' "$LIC/THIRD-PARTY-LICENSES" || fail "libmd not indexed"
pass "libbsd, libmd and Urbanist notices are staged"

# Fetch must not print the sha256sum OK line. Full generate needs a cargo
# that can read edition 2024; the release GUI job runs that half.
bash "$DIST/test-cargo-about.sh" --fetch-only
