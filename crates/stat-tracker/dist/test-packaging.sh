#!/usr/bin/env bash
# Hermetic checks for the v0.4.1 OpenSSL-shadow packaging fix.
# Run from anywhere: bash crates/stat-tracker/dist/test-packaging.sh
set -euo pipefail
# Never reach the real user manager. install.sh, uninstall.sh and
# import-session-env.sh call `systemctl --user` through SCUFFED_SYSTEMCTL;
# unset, a local run would stop and disable the developer's own tracker.
# Checks that need a recording stand-in pass their own on the command.
export SCUFFED_SYSTEMCTL=/bin/true

DIST="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
BUNDLE="$DIST/bundle-native-libs.sh"
INSTALL="$DIST/install.sh"
UNINSTALL="$DIST/uninstall.sh"

# M19 / tracker lows: tag-pinned bootstrap, atomic binary replace, tar extract.
bash "$DIST/test-bootstrap-pin.sh"
bash "$DIST/test-atomic-install.sh"
bash "$DIST/test-safe-extract.sh"
# The tessdata check always runs; its wording follows `ocr` in config.toml.
bash "$DIST/test-ocr-off.sh"
# glibc floor comparator used by the release clean-room step.
bash "$DIST/check-bundled-glibc.sh" --expect-ok 2.35 2.35
bash "$DIST/check-bundled-glibc.sh" --expect-ok 2.34 2.35
bash "$DIST/check-bundled-glibc.sh" --expect-ok 2.2.5 2.35
bash "$DIST/check-bundled-glibc.sh" --expect-fail 2.36 2.35
bash "$DIST/check-bundled-glibc.sh" --expect-fail 2.35.1 2.35
echo "PASS  glibc floor comparator"
FAILS=0

pass() { echo "PASS  $*"; }
fail() { echo "FAIL  $*" >&2; FAILS=$((FAILS + 1)); }

# ── DENY regex: OpenSSL host-provided, OCR libs not denied ───────────────────

DENY="$("$BUNDLE" --print-deny)"
for name in libcrypto.so.3 libcrypto.so libssl.so.3 libssl.so.3.0.2; do
    if echo "$name" | grep -qE "$DENY"; then
        pass "deny matches $name"
    else
        fail "deny should match $name (DENY=$DENY)"
    fi
done
for name in liblept.so.5 libtesseract.so.4 libtesseract.so.5 libxdo.so.3 libpng16.so.16; do
    if echo "$name" | grep -qE "$DENY"; then
        fail "deny must not match OCR/GUI lib $name"
    else
        pass "deny leaves $name bundleable"
    fi
done

# ── install.sh: isolate libs, skip OpenSSL, clean v0.4.0 leftovers ───────────

TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT

PKG="$TMP/pkg"
PREFIX="$TMP/prefix"
HOME_DIR="$TMP/home"
mkdir -p "$PKG/bin" "$PKG/assets" \
    "$PKG/lib/scuffed-stat-tracker/ocr" \
    "$PKG/lib/scuffed-stat-tracker/gui" \
    "$PREFIX/bin" "$PREFIX/lib" \
    "$PREFIX/share/scuffed-stat-tracker" \
    "$HOME_DIR"

cat > "$PKG/bin/scuffed-stat-tracker" <<'EOF'
#!/bin/sh
echo "scuffed-stat-tracker 0.4.1"
EOF
cat > "$PKG/bin/stat-tracker-gui" <<'EOF'
#!/bin/sh
echo "stat-tracker-gui stub"
EOF
chmod +x "$PKG/bin/scuffed-stat-tracker" "$PKG/bin/stat-tracker-gui"
printf '[Desktop Entry]\nName=test\n' > "$PKG/assets/scuffed-stat-tracker.desktop"
printf '[Unit]\nDescription=test\n' > "$PKG/assets/scuffed-stat-tracker.service"
cp "$INSTALL" "$PKG/install.sh"
cp "$DIST/install-paths.sh" "$PKG/install-paths.sh"
cp "$UNINSTALL" "$PKG/uninstall.sh"

# Tarball contents: OCR + GUI libs, plus a sneaky OpenSSL that must be skipped.
printf 'ocr-lept\n' > "$PKG/lib/scuffed-stat-tracker/ocr/liblept.so.5"
printf 'ocr-tess\n' > "$PKG/lib/scuffed-stat-tracker/ocr/libtesseract.so.5"
printf 'BAD-crypto\n' > "$PKG/lib/scuffed-stat-tracker/ocr/libcrypto.so.3"
printf 'BAD-ssl\n' > "$PKG/lib/scuffed-stat-tracker/ocr/libssl.so.3"
printf 'gui-xdo\n' > "$PKG/lib/scuffed-stat-tracker/gui/libxdo.so.3"

# Simulate a v0.4.0 install: flat $PREFIX/lib OpenSSL + OCR on the old RUNPATH.
printf 'OLD-crypto\n' > "$PREFIX/lib/libcrypto.so.3"
printf 'OLD-ssl\n' > "$PREFIX/lib/libssl.so.3"
printf 'OLD-lept\n' > "$PREFIX/lib/liblept.so.5"
# A file the user owns in $PREFIX/lib - not in our manifest, must survive.
printf 'keep-me\n' > "$PREFIX/lib/libsomething-else.so.1"
# Older OCR dir: Tesseract 4 soname next to where 5 will be installed.
mkdir -p "$PREFIX/lib/scuffed-stat-tracker/ocr"
printf 'OLD-tess4\n' > "$PREFIX/lib/scuffed-stat-tracker/ocr/libtesseract.so.4"
printf 'OLD-tess4-real\n' > "$PREFIX/lib/scuffed-stat-tracker/ocr/libtesseract.so.4.0.1"
{
    echo "$PREFIX/bin/scuffed-stat-tracker"
    echo "$PREFIX/lib/libcrypto.so.3"
    echo "$PREFIX/lib/libssl.so.3"
    echo "$PREFIX/lib/liblept.so.5"
    echo "$PREFIX/lib/scuffed-stat-tracker/ocr/libtesseract.so.4"
    echo "$PREFIX/lib/scuffed-stat-tracker/ocr/libtesseract.so.4.0.1"
} > "$PREFIX/share/scuffed-stat-tracker/install-manifest.txt"

# HOME is used for tessdata / desktop; keep it inside TMP.
# Must run the in-tarball installer so PKG_ROOT is the fake tree.
# An mv shim logs where atomic_install renames each file into place, so the
# order the files land in can be checked below.
SHIM="$TMP/shim"
MV_LOG="$TMP/mv.log"
mkdir -p "$SHIM"
REAL_MV="$(command -v mv)"
cat > "$SHIM/mv" <<EOF
#!/bin/bash
printf '%s\n' "\${!#}" >> "$MV_LOG"
exec "$REAL_MV" "\$@"
EOF
chmod +x "$SHIM/mv"
HOME="$HOME_DIR" PREFIX="$PREFIX" SKIP_INTEGRATION=1 PATH="$SHIM:$PATH" \
    "$PKG/install.sh" >/dev/null 2>"$TMP/install1.err"

# An install cut off part way must never leave new binaries beside old
# libs: every bundled lib lands before either binary, and the libs this
# tarball replaces go only after both binaries are in place.
last_lib="$(grep -n "^$PREFIX/lib/scuffed-stat-tracker/\(ocr\|gui\)/" "$MV_LOG" | tail -1 | cut -d: -f1)"
first_bin="$(grep -nx "$PREFIX/bin/\(scuffed-stat-tracker\|stat-tracker-gui\)" "$MV_LOG" | head -1 | cut -d: -f1)"
if [[ -n "$last_lib" && -n "$first_bin" && "$last_lib" -lt "$first_bin" ]]; then
    pass "bundled libs are in place before the binaries"
else
    fail "a binary was installed before the bundled libs (last lib $last_lib, first bin $first_bin)"
    cat "$MV_LOG" >&2
fi
line_of() { grep -n -- "$1" "$TMP/install1.err" | head -1 | cut -d: -f1; }
libs_at="$(line_of 'Installed [0-9]* bundled libs')"
bins_at="$(line_of 'Installed binaries')"
flat_at="$(line_of 'leftover v0.4.0 lib')"
tess_at="$(line_of 'Removed leftover libtesseract.so.4')"
if [[ -n "$libs_at" && -n "$bins_at" && -n "$flat_at" && -n "$tess_at" \
    && "$libs_at" -lt "$bins_at" && "$bins_at" -lt "$flat_at" && "$bins_at" -lt "$tess_at" ]]; then
    pass "replaced libs are removed after the binaries"
else
    fail "install order was libs=$libs_at bins=$bins_at flat=$flat_at tess4=$tess_at"
    cat "$TMP/install1.err" >&2
fi

# OpenSSL from the tarball must not be installed anywhere under PREFIX.
if [[ -e "$PREFIX/lib/scuffed-stat-tracker/ocr/libcrypto.so.3" \
   || -e "$PREFIX/lib/scuffed-stat-tracker/ocr/libssl.so.3" \
   || -e "$PREFIX/lib/libcrypto.so.3" \
   || -e "$PREFIX/lib/libssl.so.3" ]]; then
    fail "OpenSSL landed under PREFIX"
    find "$PREFIX/lib" -name 'libcrypto.so*' -o -name 'libssl.so*' >&2 || true
else
    pass "OpenSSL not installed under PREFIX"
fi

# Isolated OCR / GUI libs installed.
if [[ -f "$PREFIX/lib/scuffed-stat-tracker/ocr/liblept.so.5" \
   && -f "$PREFIX/lib/scuffed-stat-tracker/ocr/libtesseract.so.5" \
   && ! -e "$PREFIX/lib/scuffed-stat-tracker/ocr/libtesseract.so.4" \
   && ! -e "$PREFIX/lib/scuffed-stat-tracker/ocr/libtesseract.so.4.0.1" ]]; then
    pass "OCR libs isolated and leftover libtesseract.so.4 removed"
else
    fail "OCR libs missing, or leftover libtesseract.so.4 still installed"
    find "$PREFIX/lib" -type f >&2 || true
fi
if [[ -f "$PREFIX/lib/scuffed-stat-tracker/gui/libxdo.so.3" ]]; then
    pass "GUI libxdo isolated under lib/scuffed-stat-tracker/gui"
else
    fail "GUI libxdo missing from private gui dir"
fi

# v0.4.0 leftover flat OCR lib removed (was in the old manifest).
if [[ -e "$PREFIX/lib/liblept.so.5" ]]; then
    fail "leftover flat liblept.so.5 still in PREFIX/lib"
else
    pass "leftover flat OCR lib removed from PREFIX/lib"
fi

# User-owned file in PREFIX/lib must survive.
if [[ -f "$PREFIX/lib/libsomething-else.so.1" ]]; then
    pass "non-manifest file in PREFIX/lib kept"
else
    fail "installer deleted a file it did not install"
fi

# Manifest: new private paths present, leftover openssl paths gone.
MANIFEST="$PREFIX/share/scuffed-stat-tracker/install-manifest.txt"
if grep -qx "$PREFIX/lib/scuffed-stat-tracker/ocr/liblept.so.5" "$MANIFEST" \
   && grep -qx "$PREFIX/lib/scuffed-stat-tracker/ocr/libtesseract.so.5" "$MANIFEST" \
   && grep -qx "$PREFIX/lib/scuffed-stat-tracker/gui/libxdo.so.3" "$MANIFEST"; then
    pass "manifest lists isolated lib paths"
else
    fail "manifest missing isolated lib paths"
    cat "$MANIFEST" >&2
fi
if grep -E 'libtesseract\.so\.4' "$MANIFEST"; then
    fail "manifest still lists libtesseract.so.4"
else
    pass "manifest has no libtesseract.so.4"
fi
if grep -E 'libcrypto\.so|libssl\.so' "$MANIFEST"; then
    fail "manifest still lists OpenSSL paths"
    grep -E 'libcrypto\.so|libssl\.so' "$MANIFEST" >&2
else
    pass "manifest has no OpenSSL paths"
fi

# ── flat pre-0.4.1 tarball fallback: skip OpenSSL, isolate into ocr/ ─────────

PKG2="$TMP/pkg-flat"
PREFIX2="$TMP/prefix-flat"
mkdir -p "$PKG2/bin" "$PKG2/assets" "$PKG2/lib" "$PREFIX2"
cp "$PKG/bin/"* "$PKG2/bin/"
cp "$PKG/assets/"* "$PKG2/assets/"
cp "$INSTALL" "$PKG2/install.sh"
cp "$DIST/install-paths.sh" "$PKG2/install-paths.sh"
cp "$UNINSTALL" "$PKG2/uninstall.sh"
printf 'flat-lept\n' > "$PKG2/lib/liblept.so.5"
printf 'flat-crypto\n' > "$PKG2/lib/libcrypto.so.3"

HOME="$HOME_DIR" PREFIX="$PREFIX2" SKIP_INTEGRATION=1 \
    "$PKG2/install.sh" >/dev/null

if [[ -f "$PREFIX2/lib/scuffed-stat-tracker/ocr/liblept.so.5" \
   && ! -e "$PREFIX2/lib/libcrypto.so.3" \
   && ! -e "$PREFIX2/lib/scuffed-stat-tracker/ocr/libcrypto.so.3" ]]; then
    pass "flat tarball fallback isolates OCR and skips OpenSSL"
else
    fail "flat tarball fallback did not isolate/skip correctly"
    find "$PREFIX2/lib" -type f >&2 || true
fi

# ── uninstall removes isolated tree ──────────────────────────────────────────

PREFIX="$PREFIX2" HOME="$HOME_DIR" \
    "$PREFIX2/bin/scuffed-stat-tracker-uninstall" --yes >/dev/null
if [[ -e "$PREFIX2/lib/scuffed-stat-tracker" ]]; then
    fail "uninstall left lib/scuffed-stat-tracker behind"
else
    pass "uninstall removed isolated lib tree"
fi

# A tarball that still ships libtesseract.so.4 keeps that file.
PKG4="$TMP/pkg-so4"
PREFIX4="$TMP/prefix-so4"
rm -rf "$PKG4"
cp -a "$PKG" "$PKG4"
rm -f "$PKG4/lib/scuffed-stat-tracker/ocr/libtesseract.so.5"
printf 'shipped4\n' > "$PKG4/lib/scuffed-stat-tracker/ocr/libtesseract.so.4"
mkdir -p "$PREFIX4/lib/scuffed-stat-tracker/ocr"
printf 'preexisting4\n' > "$PREFIX4/lib/scuffed-stat-tracker/ocr/libtesseract.so.4"
HOME="$HOME_DIR" PREFIX="$PREFIX4" SKIP_INTEGRATION=1 \
    "$PKG4/install.sh" >/dev/null
if grep -qx 'shipped4' "$PREFIX4/lib/scuffed-stat-tracker/ocr/libtesseract.so.4"; then
    pass "tarball that ships libtesseract.so.4 keeps it"
else
    fail "installer removed libtesseract.so.4 that the tarball shipped"
fi

# Update already deleted .so.4. Uninstall of that prefix removes .so.5 too.
PREFIX="$PREFIX" HOME="$HOME_DIR" \
    "$PREFIX/bin/scuffed-stat-tracker-uninstall" --yes >/dev/null
if [[ -e "$PREFIX/lib/scuffed-stat-tracker/ocr/libtesseract.so.4" \
   || -e "$PREFIX/lib/scuffed-stat-tracker/ocr/libtesseract.so.4.0.1" \
   || -e "$PREFIX/lib/scuffed-stat-tracker/ocr/libtesseract.so.5" ]]; then
    fail "uninstall left a tesseract library behind"
else
    pass "uninstall removed bundled libtesseract.so.5"
fi

# ── smoke check before restart (#953) ────────────────────────────────────────
# A binary that cannot load must not restart a running tracker, must name
# the missing soname (not a library that resolved, and not the old
# "display stack/evdev" guess), and must exit non-zero. The in-app updater
# treats exit 0 as success.
#
# ldd reports libc.so.6 as present and both libssl.so.3 and libcrypto.so.3
# as missing. The loader text names only libssl.so.3, the way the dynamic
# loader stops at the first missing soname. The message has to carry both
# missing names, so a parser that prints the loader line alone, or every
# soname on the map, fails this check.

smoke_pkg() {
    local pkg="$1"
    mkdir -p "$pkg/bin" "$pkg/assets"
    printf '%s\n' '#!/bin/sh' 'echo stat-tracker-gui' > "$pkg/bin/stat-tracker-gui"
    chmod +x "$pkg/bin/stat-tracker-gui"
    cp "$INSTALL" "$pkg/install.sh"
    cp "$DIST/install-paths.sh" "$pkg/install-paths.sh"
    cp "$DIST/systemd-unit.sh" "$DIST/import-session-env.sh" "$pkg/"
    cp "$DIST/../assets/scuffed-stat-tracker.desktop" \
        "$DIST/../assets/scuffed-stat-tracker.service" \
        "$DIST/../assets/scuffed-stat-tracker-session.service" \
        "$pkg/assets/"
    chmod +x "$pkg/install.sh" "$pkg/import-session-env.sh"
}

SMOKE_PKG="$TMP/pkg-smoke"
SMOKE_PREFIX="$TMP/prefix-smoke"
SMOKE_HOME="$TMP/home-smoke"
SMOKE_LOG="$TMP/systemctl-smoke.log"
SMOKE_SHIM="$TMP/shim-smoke"
SMOKE_PROC="$TMP/noproc-smoke"
mkdir -p "$SMOKE_HOME" "$SMOKE_PREFIX" "$SMOKE_SHIM" "$SMOKE_PROC"
smoke_pkg "$SMOKE_PKG"
cat > "$SMOKE_PKG/bin/scuffed-stat-tracker" << 'EOF'
#!/bin/sh
echo "scuffed-stat-tracker: error while loading shared libraries: libssl.so.3: cannot open shared object file: No such file or directory" >&2
exit 127
EOF
chmod +x "$SMOKE_PKG/bin/scuffed-stat-tracker"
# libc resolved, two sonames missing. Leading whitespace matches ldd.
cat > "$SMOKE_SHIM/ldd" << 'EOF'
#!/bin/sh
printf '%s\n' \
    '	linux-vdso.so.1 (0x00007fff00000000)' \
    '	libc.so.6 => /usr/lib/libc.so.6 (0x00007f0000000000)' \
    '	libssl.so.3 => not found' \
    '	libcrypto.so.3 => not found'
EOF
chmod +x "$SMOKE_SHIM/ldd"
# Exit 0 for every call, including is-active, so the unit looks running.
# try-restart would be recorded if the install restarted it.
cat > "$SMOKE_SHIM/systemctl" << EOF
#!/bin/sh
printf '%s\n' "\$*" >> "$SMOKE_LOG"
exit 0
EOF
chmod +x "$SMOKE_SHIM/systemctl"
rm -f "$SMOKE_LOG"
set +e
HOME="$SMOKE_HOME" PREFIX="$SMOKE_PREFIX" \
    PATH="$SMOKE_SHIM:$PATH" \
    SCUFFED_SYSTEMCTL="$SMOKE_SHIM/systemctl" \
    SCUFFED_PROC_ROOT="$SMOKE_PROC" \
    "$SMOKE_PKG/install.sh" >"$TMP/smoke.out" 2>"$TMP/smoke.err"
smoke_rc=$?
set -e
if [[ "$smoke_rc" -ne 0 ]]; then
    pass "missing library: install exits non-zero (rc=$smoke_rc)"
else
    fail "missing library: install exited 0"
    cat "$TMP/smoke.err" >&2
fi
if [[ -f "$SMOKE_LOG" ]] && grep -q 'try-restart' "$SMOKE_LOG"; then
    fail "missing library: running tracker was restarted: $(cat "$SMOKE_LOG")"
else
    pass "missing library: running tracker was not restarted"
fi
if grep -q 'Restarted the running tracker' "$TMP/smoke.err"; then
    fail "missing library: install said it restarted the tracker"
else
    pass "missing library: install did not say it restarted the tracker"
fi
missing_line="$(grep 'Missing library:' "$TMP/smoke.err" || true)"
if [[ "$missing_line" == *"libssl.so.3"* && "$missing_line" == *"libcrypto.so.3"* \
    && "$missing_line" != *"libc.so.6"* && "$missing_line" != *" not"* ]]; then
    pass "missing library: message names libssl.so.3 and libcrypto.so.3"
else
    fail "missing library: message did not name the missing sonames: ${missing_line:-<none>}"
    cat "$TMP/smoke.err" >&2
fi
if grep -q 'display stack' "$TMP/smoke.err"; then
    fail "missing library: message still guesses display stack/evdev"
else
    pass "missing library: message does not guess display stack/evdev"
fi
if grep -q 'Installation complete' "$TMP/smoke.err"; then
    fail "missing library: install reported complete"
else
    pass "missing library: install does not report complete"
fi

# ldd has nothing to say (not a dynamic executable). The loader line is
# the only place the soname appears, and it must still be named.
FALLBACK_PKG="$TMP/pkg-smoke-fallback"
FALLBACK_PREFIX="$TMP/prefix-smoke-fallback"
FALLBACK_LOG="$TMP/systemctl-smoke-fallback.log"
FALLBACK_SHIM="$TMP/shim-smoke-fallback"
mkdir -p "$FALLBACK_SHIM"
smoke_pkg "$FALLBACK_PKG"
cp "$SMOKE_PKG/bin/scuffed-stat-tracker" "$FALLBACK_PKG/bin/scuffed-stat-tracker"
chmod +x "$FALLBACK_PKG/bin/scuffed-stat-tracker"
cat > "$FALLBACK_SHIM/ldd" << 'EOF'
#!/bin/sh
echo '	not a dynamic executable'
EOF
chmod +x "$FALLBACK_SHIM/ldd"
cat > "$FALLBACK_SHIM/systemctl" << EOF
#!/bin/sh
printf '%s\n' "\$*" >> "$FALLBACK_LOG"
exit 0
EOF
chmod +x "$FALLBACK_SHIM/systemctl"
rm -f "$FALLBACK_LOG"
set +e
HOME="$SMOKE_HOME" PREFIX="$FALLBACK_PREFIX" \
    PATH="$FALLBACK_SHIM:$PATH" \
    SCUFFED_SYSTEMCTL="$FALLBACK_SHIM/systemctl" \
    SCUFFED_PROC_ROOT="$SMOKE_PROC" \
    "$FALLBACK_PKG/install.sh" >"$TMP/smoke-fallback.out" 2>"$TMP/smoke-fallback.err"
fallback_rc=$?
set -e
if [[ "$fallback_rc" -ne 0 ]]; then
    pass "loader line: install exits non-zero (rc=$fallback_rc)"
else
    fail "loader line: install exited 0"
fi
if [[ -f "$FALLBACK_LOG" ]] && grep -q 'try-restart' "$FALLBACK_LOG"; then
    fail "loader line: running tracker was restarted: $(cat "$FALLBACK_LOG")"
else
    pass "loader line: running tracker was not restarted"
fi
fallback_line="$(grep 'Missing library:' "$TMP/smoke-fallback.err" || true)"
if [[ "$fallback_line" == *"libssl.so.3"* && "$fallback_line" != *"not a dynamic executable"* ]]; then
    pass "loader line: message names libssl.so.3"
else
    fail "loader line: message did not name libssl.so.3: ${fallback_line:-<none>}"
    cat "$TMP/smoke-fallback.err" >&2
fi

# The restart helper itself refuses when told the new binary did not run,
# even if the unit is active. Omitting the flag still restarts (source builds).
# shellcheck source=systemd-unit.sh
source "$DIST/systemd-unit.sh"
GUARD_LOG="$TMP/restart-guard.log"
cat > "$TMP/guard-systemctl" << EOF
#!/bin/sh
printf '%s\n' "\$*" >> "$GUARD_LOG"
exit 0
EOF
chmod +x "$TMP/guard-systemctl"
: > "$GUARD_LOG"
guard_out="$(restart_running_daemon "$TMP/guard-systemctl" 0)"
if [[ -n "$guard_out" ]] || grep -q 'try-restart' "$GUARD_LOG"; then
    fail "restart_running_daemon restarted when the binary did not run: ${guard_out:-<empty>} $(cat "$GUARD_LOG")"
else
    pass "restart_running_daemon skips restart when the binary did not run"
fi
: > "$GUARD_LOG"
guard_out="$(restart_running_daemon "$TMP/guard-systemctl" 1)"
if [[ "$guard_out" == restarted ]] && grep -q 'try-restart' "$GUARD_LOG"; then
    pass "restart_running_daemon still restarts when the binary ran"
else
    fail "restart_running_daemon did not restart a running unit: ${guard_out:-<empty>} $(cat "$GUARD_LOG")"
fi
: > "$GUARD_LOG"
guard_out="$(restart_running_daemon "$TMP/guard-systemctl")"
if [[ "$guard_out" == restarted ]] && grep -q 'try-restart' "$GUARD_LOG"; then
    pass "restart_running_daemon still restarts when the flag is omitted"
else
    fail "restart_running_daemon without the flag did not restart: ${guard_out:-<empty>} $(cat "$GUARD_LOG")"
fi

if [[ $FAILS -ne 0 ]]; then
    echo "$FAILS check(s) failed" >&2
    exit 1
fi
echo "All packaging checks passed."
