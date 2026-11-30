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
# What a running install already has. A failed pre-check must not change it,
# including a library this tarball would otherwise add.
mkdir -p "$SMOKE_PREFIX/bin" "$SMOKE_PREFIX/lib/scuffed-stat-tracker/ocr" \
    "$SMOKE_PREFIX/share/scuffed-stat-tracker"
printf 'OLD-DAEMON\n' > "$SMOKE_PREFIX/bin/scuffed-stat-tracker"
printf 'OLD-GUI\n' > "$SMOKE_PREFIX/bin/stat-tracker-gui"
printf 'OLD-LIB\n' > "$SMOKE_PREFIX/lib/scuffed-stat-tracker/ocr/liblept.so.5"
printf 'OLD-MANIFEST\n' > "$SMOKE_PREFIX/share/scuffed-stat-tracker/install-manifest.txt"
mkdir -p "$SMOKE_PKG/lib/scuffed-stat-tracker/ocr"
printf 'NEW-LIB\n' > "$SMOKE_PKG/lib/scuffed-stat-tracker/ocr/libarchive.so.13"
snap_prefix() { find "$1" -type f -exec cksum {} + | sort; }
smoke_before="$(snap_prefix "$SMOKE_PREFIX")"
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
missing_line="$(grep 'Missing libraries:' "$TMP/smoke.err" || true)"
if [[ "$missing_line" == *"libssl.so.3"* && "$missing_line" == *"libcrypto.so.3"* \
    && "$missing_line" != *"libc.so.6"* && "$missing_line" != *" not"* ]]; then
    pass "missing library: message names libssl.so.3 and libcrypto.so.3"
else
    fail "missing library: message did not name the missing sonames: ${missing_line:-<none>}"
    cat "$TMP/smoke.err" >&2
fi
smoke_last="$(grep -v '^[[:space:]]*$' "$TMP/smoke.err" | tail -n 1)"
if [[ "$smoke_last" == *'Missing libraries:'*'libssl.so.3'* ]]; then
    pass "missing library: sonames are the last log line"
else
    fail "missing library: last line was not the soname list: ${smoke_last:-<none>}"
fi
if grep -q 'run the update again' "$TMP/smoke.err"; then
    pass "missing library: message says to run the update again"
else
    fail "missing library: no next step in the message"
fi
smoke_after="$(snap_prefix "$SMOKE_PREFIX")"
if [[ "$smoke_before" == "$smoke_after" ]] \
    && [[ ! -e "$SMOKE_PREFIX/lib/scuffed-stat-tracker/ocr/libarchive.so.13" ]] \
    && grep -qx 'OLD-DAEMON' "$SMOKE_PREFIX/bin/scuffed-stat-tracker" \
    && grep -qx 'OLD-LIB' "$SMOKE_PREFIX/lib/scuffed-stat-tracker/ocr/liblept.so.5"; then
    pass "missing library: installed daemon, libs and manifest were not changed"
else
    fail "missing library: installed files changed"
    printf 'before:\n%s\nafter:\n%s\n' "$smoke_before" "$smoke_after" >&2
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
fallback_line="$(grep 'Missing libraries:' "$TMP/smoke-fallback.err" || true)"
if [[ "$fallback_line" == *"libssl.so.3"* && "$fallback_line" != *"not a dynamic executable"* ]]; then
    pass "loader line: message names libssl.so.3"
else
    fail "loader line: message did not name libssl.so.3: ${fallback_line:-<none>}"
    cat "$TMP/smoke-fallback.err" >&2
fi

# ldd is not on PATH. The loader line is the only source of the soname.
# One directory of symlinks, in PATH order, so the first directory that
# has a name wins, the same way the shell looks a command up. A name is
# skipped once it is linked. [[ -e ]] is not enough for that: it follows
# the link, so a dangling name already linked (grub-ntldr-img on the CI
# image, present under both /usr/bin and /bin) looks absent and ln fails.
NOLDD_PKG="$TMP/pkg-smoke-noldd"
NOLDD_PREFIX="$TMP/prefix-smoke-noldd"
NOLDD_BIN="$TMP/bin-no-ldd"
mkdir -p "$NOLDD_BIN"
IFS=':' read -ra noldd_dirs <<< "$PATH"
for noldd_dir in "${noldd_dirs[@]}"; do
    [[ -n "$noldd_dir" && -d "$noldd_dir" ]] || continue
    for noldd_cmd in "$noldd_dir"/*; do
        # Same rule as the shell: only a regular executable file is a
        # command. A 644 script earlier on PATH must not hide /usr/bin/env,
        # and a dangling symlink is not a command either.
        [[ -f "$noldd_cmd" && -x "$noldd_cmd" ]] || continue
        noldd_base="${noldd_cmd##*/}"
        [[ "$noldd_base" == ldd ]] && continue
        [[ -e "$NOLDD_BIN/$noldd_base" || -L "$NOLDD_BIN/$noldd_base" ]] && continue
        ln -s "$noldd_cmd" "$NOLDD_BIN/$noldd_base"
    done
done
smoke_pkg "$NOLDD_PKG"
cp "$SMOKE_PKG/bin/scuffed-stat-tracker" "$NOLDD_PKG/bin/scuffed-stat-tracker"
chmod +x "$NOLDD_PKG/bin/scuffed-stat-tracker"
mkdir -p "$NOLDD_PREFIX/bin"
printf 'OLD-DAEMON\n' > "$NOLDD_PREFIX/bin/scuffed-stat-tracker"
set +e
HOME="$SMOKE_HOME" PREFIX="$NOLDD_PREFIX" \
    PATH="$NOLDD_BIN" \
    SCUFFED_SYSTEMCTL=/bin/true \
    SCUFFED_PROC_ROOT="$SMOKE_PROC" \
    "$NOLDD_PKG/install.sh" >"$TMP/noldd.out" 2>"$TMP/noldd.err"
noldd_rc=$?
set -e
if [[ "$noldd_rc" -ne 0 ]] && grep -q 'libssl.so.3' "$TMP/noldd.err" \
    && grep -qx 'OLD-DAEMON' "$NOLDD_PREFIX/bin/scuffed-stat-tracker" \
    && [[ ! -e "$NOLDD_BIN/ldd" && ! -L "$NOLDD_BIN/ldd" ]]; then
    pass "ldd missing from PATH: loader line names libssl.so.3 and the installed daemon stays"
else
    fail "ldd missing from PATH: rc=$noldd_rc err=$(cat "$TMP/noldd.err")"
fi

# The loader text is not a missing soname (a symbol version). It must be
# printed unchanged, including a backslash, and not through echo -e.
GLIBC_PKG="$TMP/pkg-smoke-glibc"
GLIBC_PREFIX="$TMP/prefix-smoke-glibc"
GLIBC_SHIM="$TMP/shim-smoke-glibc"
mkdir -p "$GLIBC_SHIM"
smoke_pkg "$GLIBC_PKG"
cat > "$GLIBC_PKG/bin/scuffed-stat-tracker" << 'EOF'
#!/bin/sh
printf '%s\n' 'version GLIBC_2.39 not found \t' >&2
exit 1
EOF
chmod +x "$GLIBC_PKG/bin/scuffed-stat-tracker"
cat > "$GLIBC_SHIM/ldd" << 'EOF'
#!/bin/sh
printf '%s\n' '	libc.so.6 => /usr/lib/libc.so.6 (0x1)'
EOF
chmod +x "$GLIBC_SHIM/ldd"
mkdir -p "$GLIBC_PREFIX/bin"
printf 'OLD-DAEMON\n' > "$GLIBC_PREFIX/bin/scuffed-stat-tracker"
set +e
HOME="$SMOKE_HOME" PREFIX="$GLIBC_PREFIX" \
    PATH="$GLIBC_SHIM:$PATH" \
    SCUFFED_SYSTEMCTL=/bin/true \
    SCUFFED_PROC_ROOT="$SMOKE_PROC" \
    "$GLIBC_PKG/install.sh" >"$TMP/glibc.out" 2>"$TMP/glibc.err"
glibc_rc=$?
set -e
glibc_last="$(grep -v '^[[:space:]]*$' "$TMP/glibc.err" | tail -n 1)"
if [[ "$glibc_rc" -ne 0 ]] && grep -F -q 'version GLIBC_2.39 not found \t' "$TMP/glibc.err" \
    && [[ "$glibc_last" == *'version GLIBC_2.39 not found \t'* ]] \
    && grep -qx 'OLD-DAEMON' "$GLIBC_PREFIX/bin/scuffed-stat-tracker"; then
    pass "unnamed loader text is kept literally and the installed daemon stays"
else
    fail "unnamed loader text was lost or the install changed files: rc=$glibc_rc last=${glibc_last:-<none>}"
    cat "$TMP/glibc.err" >&2
fi

# SKIP_INTEGRATION does not skip the load check.
SKIP_PREFIX="$TMP/prefix-smoke-skip"
mkdir -p "$SKIP_PREFIX/bin"
printf 'OLD-DAEMON\n' > "$SKIP_PREFIX/bin/scuffed-stat-tracker"
set +e
HOME="$SMOKE_HOME" PREFIX="$SKIP_PREFIX" SKIP_INTEGRATION=1 \
    PATH="$SMOKE_SHIM:$PATH" \
    SCUFFED_SYSTEMCTL="$SMOKE_SHIM/systemctl" \
    SCUFFED_PROC_ROOT="$SMOKE_PROC" \
    "$SMOKE_PKG/install.sh" >"$TMP/skip.out" 2>"$TMP/skip.err"
skip_rc=$?
set -e
if [[ "$skip_rc" -ne 0 ]] && grep -qx 'OLD-DAEMON' "$SKIP_PREFIX/bin/scuffed-stat-tracker" \
    && [[ ! -e "$SKIP_PREFIX/lib/scuffed-stat-tracker/ocr/libarchive.so.13" ]]; then
    pass "SKIP_INTEGRATION: a binary that cannot load still fails and changes nothing"
else
    fail "SKIP_INTEGRATION failure path changed the install or exited 0 (rc=$skip_rc)"
fi

# Only the desktop app cannot load. The installed daemon stays.
GUI_PKG="$TMP/pkg-smoke-gui"
GUI_PREFIX="$TMP/prefix-smoke-gui"
mkdir -p "$GUI_PKG/bin" "$GUI_PREFIX/bin"
smoke_pkg "$GUI_PKG"
cat > "$GUI_PKG/bin/scuffed-stat-tracker" << 'EOF'
#!/bin/sh
echo "scuffed-stat-tracker 9"
EOF
cat > "$GUI_PKG/bin/stat-tracker-gui" << 'EOF'
#!/bin/sh
echo "stat-tracker-gui: error while loading shared libraries: libgtk-3.so.0: cannot open shared object file: No such file or directory" >&2
exit 127
EOF
chmod +x "$GUI_PKG/bin/scuffed-stat-tracker" "$GUI_PKG/bin/stat-tracker-gui"
printf 'OLD-DAEMON\n' > "$GUI_PREFIX/bin/scuffed-stat-tracker"
printf 'OLD-GUI\n' > "$GUI_PREFIX/bin/stat-tracker-gui"
set +e
HOME="$SMOKE_HOME" PREFIX="$GUI_PREFIX" \
    PATH="$PATH" \
    SCUFFED_SYSTEMCTL=/bin/true \
    SCUFFED_PROC_ROOT="$SMOKE_PROC" \
    "$GUI_PKG/install.sh" >"$TMP/gui.out" 2>"$TMP/gui.err"
gui_rc=$?
set -e
if [[ "$gui_rc" -ne 0 ]] && grep -q 'libgtk-3.so.0' "$TMP/gui.err" \
    && grep -q 'desktop app cannot load' "$TMP/gui.err" \
    && grep -qx 'OLD-DAEMON' "$GUI_PREFIX/bin/scuffed-stat-tracker" \
    && grep -qx 'OLD-GUI' "$GUI_PREFIX/bin/stat-tracker-gui"; then
    pass "desktop app that cannot load is refused before anything is replaced"
else
    fail "desktop app load failure was not refused cleanly (rc=$gui_rc)"
    cat "$TMP/gui.err" >&2
fi

# Package copy loads, installed copy does not (bundled OpenSSL is skipped,
# so the two checks can disagree). The previous daemon is put back.
BACK_PKG="$TMP/pkg-smoke-backstop"
BACK_PREFIX="$TMP/prefix-backstop"
mkdir -p "$BACK_PKG/bin" "$BACK_PREFIX/bin"
smoke_pkg "$BACK_PKG"
cat > "$BACK_PKG/bin/scuffed-stat-tracker" << 'EOF'
#!/bin/sh
case "$0" in
    */.scuffed-stat-tracker-smoke/*)
        echo "scuffed-stat-tracker 9"
        ;;
    *)
        echo "error while loading shared libraries: libssl.so.3: cannot open shared object file: No such file or directory" >&2
        exit 127
        ;;
esac
EOF
chmod +x "$BACK_PKG/bin/scuffed-stat-tracker"
printf 'OLD-DAEMON\n' > "$BACK_PREFIX/bin/scuffed-stat-tracker"
set +e
HOME="$SMOKE_HOME" PREFIX="$BACK_PREFIX" \
    PATH="$PATH" \
    SCUFFED_SYSTEMCTL=/bin/true \
    SCUFFED_PROC_ROOT="$SMOKE_PROC" \
    "$BACK_PKG/install.sh" >"$TMP/back.out" 2>"$TMP/back.err"
back_rc=$?
set -e
if [[ "$back_rc" -ne 0 ]] && grep -qx 'OLD-DAEMON' "$BACK_PREFIX/bin/scuffed-stat-tracker" \
    && grep -q 'previous tracker was put back' "$TMP/back.err" \
    && grep -q 'libssl.so.3' "$TMP/back.err"; then
    pass "post-install check puts the previous daemon back"
else
    fail "post-install check did not restore the previous daemon (rc=$back_rc)"
    echo "live: $(cat "$BACK_PREFIX/bin/scuffed-stat-tracker" 2>/dev/null || echo missing)" >&2
    cat "$TMP/back.err" >&2
fi

# A hang is cut off. The installed daemon is not replaced.
HANG_PKG="$TMP/pkg-smoke-hang"
HANG_PREFIX="$TMP/prefix-smoke-hang"
mkdir -p "$HANG_PKG/bin" "$HANG_PREFIX/bin"
smoke_pkg "$HANG_PKG"
cat > "$HANG_PKG/bin/scuffed-stat-tracker" << 'EOF'
#!/bin/sh
exec sleep 30
EOF
chmod +x "$HANG_PKG/bin/scuffed-stat-tracker"
printf 'OLD-DAEMON\n' > "$HANG_PREFIX/bin/scuffed-stat-tracker"
set +e
HOME="$SMOKE_HOME" PREFIX="$HANG_PREFIX" \
    SCUFFED_SMOKE_TIMEOUT=1 \
    SCUFFED_SYSTEMCTL=/bin/true \
    SCUFFED_PROC_ROOT="$SMOKE_PROC" \
    "$HANG_PKG/install.sh" >"$TMP/hang.out" 2>"$TMP/hang.err"
hang_rc=$?
set -e
if [[ "$hang_rc" -ne 0 ]] && grep -q 'timed out' "$TMP/hang.err" \
    && ! grep -q 'Install the missing library' "$TMP/hang.err" \
    && grep -qx 'OLD-DAEMON' "$HANG_PREFIX/bin/scuffed-stat-tracker"; then
    pass "load check times out and leaves the installed daemon"
else
    fail "load check timeout did not fail closed (rc=$hang_rc)"
    cat "$TMP/hang.err" >&2
fi

# TMPDIR unusable must not fail a binary that does load. atomic_install
# names its own directory; the load check must not call mktemp.
OK_PKG="$TMP/pkg-smoke-ok"
smoke_pkg "$OK_PKG"
printf '%s\n' '#!/bin/sh' 'echo scuffed-stat-tracker 9' > "$OK_PKG/bin/scuffed-stat-tracker"
chmod +x "$OK_PKG/bin/scuffed-stat-tracker"
TMPDIR_PREFIX="$TMP/prefix-smoke-tmpdir"
mkdir -p "$TMPDIR_PREFIX"
set +e
HOME="$SMOKE_HOME" PREFIX="$TMPDIR_PREFIX" SKIP_INTEGRATION=1 \
    TMPDIR="$TMP/no-such-tmpdir" \
    SCUFFED_SYSTEMCTL=/bin/true \
    SCUFFED_PROC_ROOT="$SMOKE_PROC" \
    "$OK_PKG/install.sh" >"$TMP/tmpdir.out" 2>"$TMP/tmpdir.err"
tmpdir_rc=$?
set -e
if [[ "$tmpdir_rc" -eq 0 ]] && grep -q 'Installation complete' "$TMP/tmpdir.err"; then
    pass "unusable TMPDIR does not fail a binary that loads"
else
    fail "unusable TMPDIR failed a good install (rc=$tmpdir_rc)"
    cat "$TMP/tmpdir.err" >&2
fi

# A package file that is not executable (the same EACCES a noexec mount
# gives the extracted copy) is checked from a staged copy on the install
# filesystem, so the update still completes.
MODE_PREFIX="$TMP/prefix-smoke-mode"
mkdir -p "$MODE_PREFIX"
chmod 644 "$OK_PKG/bin/scuffed-stat-tracker" "$OK_PKG/bin/stat-tracker-gui"
set +e
HOME="$SMOKE_HOME" PREFIX="$MODE_PREFIX" SKIP_INTEGRATION=1 \
    SCUFFED_SYSTEMCTL=/bin/true \
    SCUFFED_PROC_ROOT="$SMOKE_PROC" \
    "$OK_PKG/install.sh" >"$TMP/mode.out" 2>"$TMP/mode.err"
mode_rc=$?
set -e
chmod 755 "$OK_PKG/bin/scuffed-stat-tracker" "$OK_PKG/bin/stat-tracker-gui"
if [[ "$mode_rc" -eq 0 ]] && grep -q 'Installation complete' "$TMP/mode.err" \
    && ! grep -q 'status 126' "$TMP/mode.err" \
    && ! grep -q 'Permission denied' "$TMP/mode.err"; then
    pass "a non-executable package copy is checked from the install directory"
else
    fail "a non-executable package copy was treated as a failed load (rc=$mode_rc)"
    cat "$TMP/mode.err" >&2
fi

# Status 126 is not a missing library. A script whose interpreter is not
# executable fails the same way execve fails on a noexec mount.
NOEXEC_PKG="$TMP/pkg-smoke-noexec"
NOEXEC_PREFIX="$TMP/prefix-smoke-noexec"
NOEXEC_INT="$TMP/noexec-interp"
smoke_pkg "$NOEXEC_PKG"
printf '%s\n' '#!/bin/sh' 'echo ran' > "$NOEXEC_INT"
chmod 644 "$NOEXEC_INT"
printf '%s\n' "#!$NOEXEC_INT" 'echo scuffed-stat-tracker 9' > "$NOEXEC_PKG/bin/scuffed-stat-tracker"
chmod 755 "$NOEXEC_PKG/bin/scuffed-stat-tracker"
mkdir -p "$NOEXEC_PREFIX/bin"
printf 'OLD-DAEMON\n' > "$NOEXEC_PREFIX/bin/scuffed-stat-tracker"
set +e
HOME="$SMOKE_HOME" PREFIX="$NOEXEC_PREFIX" SKIP_INTEGRATION=1 \
    SCUFFED_SYSTEMCTL=/bin/true \
    SCUFFED_PROC_ROOT="$SMOKE_PROC" \
    "$NOEXEC_PKG/install.sh" >"$TMP/noexec.out" 2>"$TMP/noexec.err"
noexec_rc=$?
set -e
if [[ "$noexec_rc" -ne 0 ]] && grep -q 'status 126' "$TMP/noexec.err" \
    && ! grep -q 'Missing libraries:' "$TMP/noexec.err" \
    && ! grep -q 'Install the missing library' "$TMP/noexec.err" \
    && grep -qx 'OLD-DAEMON' "$NOEXEC_PREFIX/bin/scuffed-stat-tracker"; then
    pass "exec failure (status 126) is not reported as a missing library"
else
    fail "exec failure was reported as a missing library (rc=$noexec_rc)"
    cat "$TMP/noexec.err" >&2
fi

# A bundled lib's own missing soname fails the package check, so the new
# lib is never copied over the installed tree. Real ELF, real ldd.
if ! command -v gcc >/dev/null 2>&1; then
    fail "gcc is required to build the bundled-lib fixture"
else
    ELF_PKG="$TMP/pkg-smoke-elf"
    ELF_PREFIX="$TMP/prefix-smoke-elf"
    ELF_BUILD="$TMP/elf-build"
    mkdir -p "$ELF_BUILD" "$ELF_PKG/bin" "$ELF_PKG/lib/scuffed-stat-tracker/ocr" "$ELF_PREFIX/bin" \
        "$ELF_PREFIX/lib/scuffed-stat-tracker/ocr"
    smoke_pkg "$ELF_PKG"
    cat > "$ELF_BUILD/miss.c" << 'EOF'
void missing(void) {}
EOF
    cat > "$ELF_BUILD/foo.c" << 'EOF'
void missing(void);
void f(void) { missing(); }
EOF
    cat > "$ELF_BUILD/main.c" << 'EOF'
void f(void);
int main(void) { f(); return 0; }
EOF
    gcc -shared -o "$ELF_BUILD/libmissing.so.1" -Wl,-soname,libmissing.so.1 "$ELF_BUILD/miss.c"
    ln -s libmissing.so.1 "$ELF_BUILD/libmissing.so"
    # shellcheck disable=SC2016 # $ORIGIN is a linker token, not a shell variable
    gcc -shared -o "$ELF_BUILD/libfoo.so.1" \
        -Wl,-soname,libfoo.so.1 "$ELF_BUILD/foo.c" \
        -L"$ELF_BUILD" -Wl,--no-as-needed -lmissing -Wl,--as-needed \
        -Wl,-rpath,'$ORIGIN'
    ln -s libfoo.so.1 "$ELF_BUILD/libfoo.so"
    # shellcheck disable=SC2016 # $ORIGIN is a linker token, not a shell variable
    gcc -o "$ELF_PKG/bin/scuffed-stat-tracker" "$ELF_BUILD/main.c" \
        -L"$ELF_BUILD" -Wl,--no-as-needed -lfoo -Wl,--as-needed \
        -Wl,-rpath,'$ORIGIN/../lib/scuffed-stat-tracker/ocr'
    cp -a "$ELF_BUILD/libfoo.so.1" "$ELF_PKG/lib/scuffed-stat-tracker/ocr/libfoo.so.1"
    chmod +x "$ELF_PKG/bin/scuffed-stat-tracker"
    printf 'OLD-DAEMON\n' > "$ELF_PREFIX/bin/scuffed-stat-tracker"
    printf 'OLD-LIB\n' > "$ELF_PREFIX/lib/scuffed-stat-tracker/ocr/liblept.so.5"
    set +e
    HOME="$SMOKE_HOME" PREFIX="$ELF_PREFIX" \
        PATH="$PATH" \
        SCUFFED_SYSTEMCTL=/bin/true \
        SCUFFED_PROC_ROOT="$SMOKE_PROC" \
        "$ELF_PKG/install.sh" >"$TMP/elf.out" 2>"$TMP/elf.err"
    elf_rc=$?
    set -e
    if [[ "$elf_rc" -ne 0 ]] && grep -q 'libmissing.so.1' "$TMP/elf.err" \
        && grep -qx 'OLD-DAEMON' "$ELF_PREFIX/bin/scuffed-stat-tracker" \
        && grep -qx 'OLD-LIB' "$ELF_PREFIX/lib/scuffed-stat-tracker/ocr/liblept.so.5" \
        && [[ ! -e "$ELF_PREFIX/lib/scuffed-stat-tracker/ocr/libfoo.so.1" ]]; then
        pass "bundled lib with a missing soname is not installed"
    else
        fail "bundled lib fixture did not fail closed (rc=$elf_rc)"
        cat "$TMP/elf.err" >&2
    fi
    # libmissing.so.1 is on LD_LIBRARY_PATH. The check clears that variable,
    # so the same package is still refused.
    set +e
    HOME="$SMOKE_HOME" PREFIX="$ELF_PREFIX" \
        PATH="$PATH" \
        LD_LIBRARY_PATH="$ELF_BUILD" \
        SCUFFED_SYSTEMCTL=/bin/true \
        SCUFFED_PROC_ROOT="$SMOKE_PROC" \
        "$ELF_PKG/install.sh" >"$TMP/elf-ld.out" 2>"$TMP/elf-ld.err"
    elf_ld_rc=$?
    set -e
    if [[ "$elf_ld_rc" -ne 0 ]] && grep -q 'libmissing.so.1' "$TMP/elf-ld.err" \
        && grep -qx 'OLD-DAEMON' "$ELF_PREFIX/bin/scuffed-stat-tracker" \
        && [[ ! -e "$ELF_PREFIX/lib/scuffed-stat-tracker/ocr/libfoo.so.1" ]]; then
        pass "LD_LIBRARY_PATH cannot hide a soname the unit will not have"
    else
        fail "LD_LIBRARY_PATH hid a missing soname (rc=$elf_ld_rc)"
        cat "$TMP/elf-ld.err" >&2
    fi
fi

# The restart helper itself refuses when told the new binary did not run,
# even if the unit is active. Omitting the flag also refuses: a caller
# that forgets it must not restart. The source installer passes 1.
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
if [[ -n "$guard_out" ]] || grep -q 'try-restart' "$GUARD_LOG"; then
    fail "restart_running_daemon restarted when the flag was omitted: ${guard_out:-<empty>} $(cat "$GUARD_LOG")"
else
    pass "restart_running_daemon does not restart when the flag is omitted"
fi

# start_enabled_daemon refuses to start when the smoke argument is not 1.
# install.sh only calls it after a passing check, so this is a direct call.
SMOKE_START="$TMP/start-smoke-ctl"
cat > "$SMOKE_START" << EOF
#!/bin/sh
case "\$*" in
    *is-enabled*) echo enabled ;;
    *is-active*) echo inactive; exit 3 ;;
esac
exit 0
EOF
chmod +x "$SMOKE_START"
start_out="$(start_enabled_daemon "$SMOKE_START" "$(date +%s)" 0)"
if [[ "$start_out" == skip-smoke ]]; then
    pass "start_enabled_daemon skips a binary that did not load"
else
    fail "start_enabled_daemon did not skip: ${start_out:-<empty>}"
fi

if [[ $FAILS -ne 0 ]]; then
    echo "$FAILS check(s) failed" >&2
    exit 1
fi
echo "All packaging checks passed."
