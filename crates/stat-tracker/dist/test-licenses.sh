#!/usr/bin/env bash
# Hermetic checks for the license bundle and the GPL soname gate.
# This file does not download cargo-about. That fetch is test-cargo-about.sh,
# which the release workflow runs on its own.
set -euo pipefail

DIST="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
fail() { echo "FAIL: $*" >&2; exit 1; }
pass() { echo "PASS: $*"; }

TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT

cat > "$TMP/rust-notices.txt" <<'EOF'
rust notices
BUSL-1.1
## Mozilla Public License 2.0

- cssparser 0.38.0
- dtoa-short 0.3.5
- option-ext 0.2.0

MPL-2.0
EOF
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
[[ -s "$LIC/native/libpng-NOTICE.txt" ]] || fail "libpng notice was not required"
[[ -s "$LIC/native/libxdo-NOTICE.txt" ]] || fail "libxdo notice was not required"
[[ -s "$LIC/native/xdotool-ubuntu-copyright" ]] || fail "xdotool copyright was not required"
[[ -s "$LIC/extra/aws-lc-sys-LICENSE" ]] || fail "aws-lc-sys license was not required"
[[ -s "$LIC/extra/webpki-roots-CCADB.txt" ]] || fail "webpki-roots notice was not required"
grep -q 'blank-letters' "$LIC/THIRD-PARTY-LICENSES" || fail "blank-letters provenance missing"
grep -q 'shadow-digits' "$LIC/THIRD-PARTY-LICENSES" || fail "shadow-digits provenance missing"
grep -q 'BUSL-1.1' "$DIST/../README.md" || fail "README does not name BUSL-1.1"
grep -q 'share/licenses/scuffed-stat-tracker' "$DIST/release-notes.sh" \
    || fail "release notes do not point at the license tree"
grep -q 'Business Source License 1.1' "$DIST/../../stat-tracker-ui/src/app.rs" \
    || fail "About does not name the Business Source License"
grep -q 'share/licenses/scuffed-stat-tracker' "$DIST/../../stat-tracker-ui/src/settings_cards.rs" \
    || fail "Settings does not point at the license tree"
pass "stage-licenses writes the notice tree"

# Minimal ELF64 with a dynamic NEEDED list. readelf -d must accept it.
elf_so() {
    python3 - "$1" "${@:2}" <<'PY'
import pathlib, struct, sys
path, needed = sys.argv[1], sys.argv[2:]
strtab = b"\0" + b"".join(n.encode() + b"\0" for n in needed)
offs = []
cursor = 1
for name in needed:
    offs.append(cursor)
    cursor += len(name) + 1
ehdr_size, phdr_size, phnum, phoff = 64, 56, 2, 64
dyn_len = (len(needed) + 3) * 16
dyn_off = phoff + phnum * phdr_size
str_off = dyn_off + dyn_len
dyn = b"".join(struct.pack("<QQ", 1, off) for off in offs)
dyn += struct.pack("<QQ", 5, str_off)
dyn += struct.pack("<QQ", 10, len(strtab))
dyn += struct.pack("<QQ", 0, 0)
file_size = str_off + len(strtab)
def phdr(p_type, off, filesz, flags):
    return struct.pack("<IIQQQQQQ", p_type, flags, off, off, off, filesz, filesz, 8)
ident = b"\x7fELF" + bytes([2, 1, 1, 0]) + b"\0" * 8
ehdr = struct.pack(
    "<16sHHIQQQIHHHHHH",
    ident, 3, 62, 1, 0, phoff, 0, 0, ehdr_size, phdr_size, phnum, 0, 0, 0,
)
pathlib.Path(path).write_bytes(ehdr + phdr(1, 0, file_size, 5) + phdr(2, dyn_off, len(dyn), 6) + dyn + strtab)
PY
}

# The denylist message, not only the allowlist. Dropping the denylist would
# still reject these names, and this grep would fail.
mkdir -p "$TMP/bad"
elf_so "$TMP/bad/libjbig.so.0"
bad_out="$(bash "$DIST/check-no-gpl-libs.sh" "$TMP/bad" --require ocr 2>&1 || true)"
printf '%s\n' "$bad_out" | grep -q 'refusing to ship libjbig.so.0' \
    || fail "libjbig was not refused by the denylist: ${bad_out}"
pass "libjbig is rejected by the denylist"

mkdir -p "$TMP/gomp"
elf_so "$TMP/gomp/libgomp.so.1"
elf_so "$TMP/gomp/libtesseract.so.5" libc.so.6
elf_so "$TMP/gomp/liblept.so.5" libpng16.so.16 libz.so.1 libm.so.6 libc.so.6
elf_so "$TMP/gomp/libpng16.so.16" libc.so.6
gomp_out="$(bash "$DIST/check-no-gpl-libs.sh" "$TMP/gomp" --require ocr 2>&1 || true)"
printf '%s\n' "$gomp_out" | grep -q 'refusing to ship libgomp.so.1' \
    || fail "libgomp was not refused by the denylist: ${gomp_out}"
pass "libgomp is rejected by the denylist"

mkdir -p "$TMP/hidden"
printf 'x\n' > "$TMP/hidden/.libjbig.so.0"
hidden_out="$(bash "$DIST/check-no-gpl-libs.sh" "$TMP/hidden" --require ocr 2>&1 || true)"
printf '%s\n' "$hidden_out" | grep -q 'refusing to ship .libjbig.so.0' \
    || fail "dotfile libjbig was skipped: ${hidden_out}"
pass "a hidden libjbig name is refused"

mkdir -p "$TMP/notelf"
printf 'x\n' > "$TMP/notelf/libtesseract.so.5"
elf_so "$TMP/notelf/liblept.so.5" libpng16.so.16 libc.so.6
elf_so "$TMP/notelf/libpng16.so.16" libc.so.6
notelf_out="$(bash "$DIST/check-no-gpl-libs.sh" "$TMP/notelf" --require ocr 2>&1 || true)"
printf '%s\n' "$notelf_out" | grep -q 'libtesseract.so.5 is not an ELF file' \
    || fail "non-ELF soname was accepted: ${notelf_out}"
pass "a non-ELF soname is rejected"

# Hide only readelf. Dropping every PATH directory that holds readelf also
# drops dirname and the other coreutils on merged /usr systems, so the check
# dies at its dirname call instead of reporting the missing readelf. Build a
# bin dir of symlinks to the external tools the check uses, without readelf.
no_readelf="$TMP/no-readelf-bin"
mkdir -p "$no_readelf"
for tool in dirname basename awk grep; do
    ln -s "$(command -v "$tool")" "$no_readelf/$tool"
done
[[ ! -e "$no_readelf/readelf" ]] || fail "readelf leaked into the no-readelf bin dir"
mkdir -p "$TMP/noreadelf"
elf_so "$TMP/noreadelf/libtesseract.so.5" libc.so.6
elf_so "$TMP/noreadelf/liblept.so.5" libc.so.6
elf_so "$TMP/noreadelf/libpng16.so.16" libc.so.6
missing_out="$(PATH="$no_readelf" /usr/bin/bash "$DIST/check-no-gpl-libs.sh" "$TMP/noreadelf" --require ocr 2>&1 || true)"
printf '%s\n' "$missing_out" | grep -q 'readelf is required' \
    || fail "missing readelf was not fatal: ${missing_out}"
pass "missing readelf fails closed"

mkdir -p "$TMP/ok"
elf_so "$TMP/ok/libtesseract.so.5" liblept.so.5 libc.so.6
elf_so "$TMP/ok/liblept.so.5" libpng16.so.16 libz.so.1 libm.so.6 libc.so.6
elf_so "$TMP/ok/libpng16.so.16" libc.so.6
bash "$DIST/check-no-gpl-libs.sh" "$TMP/ok" --require ocr
pass "png-only soname set is accepted"

# The daemon closure also pulls the X and system libraries that host
# libraries such as Mesa libgbm and libwayland link, as alpha.5 shipped.
mkdir -p "$TMP/ocr-x"
cp "$TMP/ok/"* "$TMP/ocr-x/"
for soname in libxcb.so.1 libxcb-randr.so.0 libXau.so.6 libXdmcp.so.6 \
              libexpat.so.1 libffi.so.8 libbsd.so.0 libmd.so.0; do
    elf_so "$TMP/ocr-x/$soname" libc.so.6
done
bash "$DIST/check-no-gpl-libs.sh" "$TMP/ocr-x" --require ocr
pass "OCR bundle with the X and system libraries is accepted"

mkdir -p "$TMP/ocr-unlisted"
cp "$TMP/ocr-x/"* "$TMP/ocr-unlisted/"
elf_so "$TMP/ocr-unlisted/libfoo.so.1" libc.so.6
unlisted_out="$(bash "$DIST/check-no-gpl-libs.sh" "$TMP/ocr-unlisted" --require ocr 2>&1 || true)"
printf '%s\n' "$unlisted_out" | grep -q 'soname libfoo.so.1 is not on the allowlist' \
    || fail "an unlisted soname was accepted next to the X libraries: ${unlisted_out}"
pass "an unlisted soname is still rejected in the OCR bundle"

# Lookalikes of the X and system allowlist entries. A loosened pattern
# such as libxcb.* would accept these and still pass the libfoo case.
for soname in libxcbfoo.so.1 libxcb-render.so.0 libffi.so.80 libXau.so.60 libexpat.so.10; do
    look="$TMP/ocr-lookalike-${soname}"
    mkdir -p "$look"
    cp "$TMP/ocr-x/"* "$look/"
    elf_so "$look/$soname" libc.so.6
    look_out="$(bash "$DIST/check-no-gpl-libs.sh" "$look" --require ocr 2>&1 || true)"
    printf '%s\n' "$look_out" | grep -q "soname ${soname} is not on the allowlist" \
        || fail "lookalike soname ${soname} was accepted: ${look_out}"
done
pass "lookalike X and system sonames are still rejected"

mkdir -p "$TMP/ocr-x-nonotice" "$TMP/notices-no-xcb"
cp "$TMP/ocr-x/"* "$TMP/ocr-x-nonotice/"
cp -a "$DIST/third-party/." "$TMP/notices-no-xcb/"
rm "$TMP/notices-no-xcb/native/libxcb-1.14-copyright"
if SST_LICENSE_NOTICES="$TMP/notices-no-xcb" \
    bash "$DIST/check-no-gpl-libs.sh" "$TMP/ocr-x-nonotice" --require ocr; then
    fail "libxcb without its copyright file was accepted"
fi
pass "an X library without its copyright file is rejected"

mkdir -p "$TMP/needed"
elf_so "$TMP/needed/libtesseract.so.5" libc.so.6
elf_so "$TMP/needed/liblept.so.5" libpng16.so.16 libjbig.so.0 libc.so.6
elf_so "$TMP/needed/libpng16.so.16" libc.so.6
needed_out="$(bash "$DIST/check-no-gpl-libs.sh" "$TMP/needed" --require ocr 2>&1 || true)"
printf '%s\n' "$needed_out" | grep -q 'liblept.so.5 NEEDED a library we do not ship' \
    || fail "NEEDED libjbig was accepted: ${needed_out}"
pass "readelf NEEDED libjbig is rejected"

mkdir -p "$TMP/gui-only"
elf_so "$TMP/gui-only/libxdo.so.3" libc.so.6
elf_so "$TMP/gui-only/libbsd.so.0" libc.so.6
elf_so "$TMP/gui-only/libmd.so.0" libc.so.6
gui_only_out="$(bash "$DIST/check-no-gpl-libs.sh" "$TMP/gui-only" 2>&1 || true)"
printf '%s\n' "$gui_only_out" | grep -q 'no --require was given' \
    || fail "GUI-only directory was accepted without --require: ${gui_only_out}"
bash "$DIST/check-no-gpl-libs.sh" "$TMP/gui-only" --require gui
pass "GUI-only directory needs --require gui"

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
elf_so "$TMP/nonotice/libpng16.so.16" libc.so.6
if SST_LICENSE_NOTICES="$TMP/empty-notices" \
    bash "$DIST/check-no-gpl-libs.sh" "$TMP/nonotice" --require ocr; then
    fail "libpng without a notice file was accepted"
fi
pass "allowed soname without a notice is rejected"

mkdir -p "$TMP/gui"
elf_so "$TMP/gui/libxdo.so.3" libc.so.6
elf_so "$TMP/gui/libbsd.so.0" libc.so.6
elf_so "$TMP/gui/libmd.so.0" libc.so.6
bash "$DIST/check-no-gpl-libs.sh" "$TMP/gui" --require gui
grep -q 'Copyright 2024 The Urbanist Project Authors' \
    "$LIC/fonts/urbanist-OFL.txt" || fail "Urbanist copyright missing"
grep -q 'libbsd.so.0' "$LIC/THIRD-PARTY-LICENSES" || fail "libbsd not indexed"
grep -q 'libmd.so.0' "$LIC/THIRD-PARTY-LICENSES" || fail "libmd not indexed"
pass "libbsd, libmd and Urbanist notices are staged"

# A cached cargo-about at a predictable path is re-hashed. A poisoned
# binary must not be reused. The tarball is local, so this stays offline.
about_src="$TMP/about-src"
mkdir -p "$about_src"
printf '%s\n' '#!/bin/sh' 'echo cargo-about 0.9.3' > "$about_src/cargo-about"
chmod +x "$about_src/cargo-about"
tar -czf "$TMP/about.tgz" -C "$about_src" cargo-about
about_sha="$(sha256sum "$TMP/about.tgz" | awk '{print $1}')"
about_bin="$(sha256sum "$about_src/cargo-about" | awk '{print $1}')"
about_dest="$TMP/about-dest"
mkdir -p "$about_dest"
printf '%s\n' '#!/bin/sh' 'echo poisoned' > "$about_dest/cargo-about"
chmod +x "$about_dest/cargo-about"
about_got="$(
    CARGO_ABOUT_DEST="$about_dest" \
    CARGO_ABOUT_URL="file://${TMP}/about.tgz" \
    CARGO_ABOUT_SHA256="$about_sha" \
    CARGO_ABOUT_BIN_SHA256="$about_bin" \
    bash "$DIST/fetch-cargo-about.sh"
)"
[[ "$about_got" == "$about_dest" ]] || fail "fetch stdout is not the dest: ${about_got}"
cmp -s "$about_dest/cargo-about" "$about_src/cargo-about" \
    || fail "poisoned cargo-about was reused"
about_again="$(
    CARGO_ABOUT_DEST="$about_dest" \
    CARGO_ABOUT_URL="file://${TMP}/about.tgz" \
    CARGO_ABOUT_SHA256="$about_sha" \
    CARGO_ABOUT_BIN_SHA256="$about_bin" \
    bash "$DIST/fetch-cargo-about.sh"
)"
[[ "$about_again" == "$about_dest" ]] || fail "hashed cache was not reused: ${about_again}"
pass "cached cargo-about is re-hashed"

# dpkg -S on the /lib spelling of a merged-/usr path. A real dpkg error
# must not be recorded as built-from-source.
# shellcheck source=record-bundled-manifest.sh
source "$DIST/record-bundled-manifest.sh"
cands="$(dpkg_path_candidates /lib/x86_64-linux-gnu/libpng16.so.16)"
printf '%s\n' "$cands" | grep -F -x -q '/usr/lib/x86_64-linux-gnu/libpng16.so.16' \
    || fail "merged /usr candidate missing: ${cands}"
cands="$(dpkg_path_candidates /usr/lib/x86_64-linux-gnu/libxdo.so.3)"
printf '%s\n' "$cands" | grep -F -x -q '/lib/x86_64-linux-gnu/libxdo.so.3' \
    || fail "merged /lib candidate missing: ${cands}"
mkdir -p "$TMP/fakebin" "$TMP/owned" "$TMP/linkdir" "$TMP/libroot/usr/lib/boom"
printf 'lib\n' > "$TMP/owned/libpng16.so.16"
ln -s "$TMP/owned/libpng16.so.16" "$TMP/linkdir/libpng16.so.16"
printf 'boom\n' > "$TMP/libroot/usr/lib/boom/libpng16.so.16"
cat > "$TMP/fakebin/dpkg" <<EOF
#!/bin/sh
if [ "\$1" = "-S" ]; then
    shift
    [ "\$1" = "--" ] && shift
    case "\$1" in
        $TMP/owned/libpng16.so.16)
            printf '%s\n' "libpng16-16:amd64: \$1"
            exit 0
            ;;
        $TMP/linkdir/libpng16.so.16)
            echo "dpkg-query: no path found matching pattern \$1" >&2
            exit 1
            ;;
        $TMP/libroot/usr/lib/boom/libpng16.so.16)
            echo "dpkg-query: database locked" >&2
            exit 2
            ;;
    esac
    echo "dpkg-query: no path found matching pattern \$1" >&2
    exit 1
fi
echo "unexpected dpkg \$*" >&2
exit 2
EOF
cat > "$TMP/fakebin/dpkg-query" <<'EOF'
#!/bin/sh
printf '1.6.37-3build5\tlibpng1.6\t1.6.37-3build5\n'
exit 0
EOF
chmod +x "$TMP/fakebin/dpkg" "$TMP/fakebin/dpkg-query"
printf 'libpng16.so.16\t%s\n' "$TMP/linkdir/libpng16.so.16" > "$TMP/sources.tsv"
PATH="$TMP/fakebin:$PATH" bash "$DIST/record-bundled-manifest.sh" \
    "$TMP/sources.tsv" "$TMP/manifest-merged.tsv"
grep -q $'libpng16-16\t1.6.37-3build5' "$TMP/manifest-merged.tsv" \
    || fail "merged /usr path was not recorded: $(cat "$TMP/manifest-merged.tsv")"
grep -q '1.6.37-3build5' "$TMP/manifest-merged.tsv" \
    || fail "dpkg version was not recorded: $(cat "$TMP/manifest-merged.tsv")"
printf 'libpng16.so.16\t%s\n' "$TMP/libroot/usr/lib/boom/libpng16.so.16" > "$TMP/sources-boom.tsv"
if PATH="$TMP/fakebin:$PATH" bash "$DIST/record-bundled-manifest.sh" \
    "$TMP/sources-boom.tsv" "$TMP/manifest-boom.tsv"; then
    fail "dpkg error was recorded as a package: $(cat "$TMP/manifest-boom.tsv" 2>/dev/null || true)"
fi
pass "dpkg -S tries the merged /usr path and fails closed"

# Notice filename versions against MANIFEST.tsv dpkg versions.
cat > "$TMP/manifest-ok.tsv" <<'EOF'
soname	path	package	version	source_package	source_version
libtesseract.so.5	/opt/tesseract/lib/libtesseract.so.5	built-from-source	-	-	-
liblept.so.5	/opt/leptonica/lib/liblept.so.5	built-from-source	-	-	-
libpng16.so.16	/usr/lib/x86_64-linux-gnu/libpng16.so.16	libpng16-16:amd64	1.6.37-3build5	libpng1.6	1.6.37-3build5
libxdo.so.3	/usr/lib/x86_64-linux-gnu/libxdo.so.3	libxdo3:amd64	1:3.20160805.1-4	xdotool	3.20160805.1-4
libbsd.so.0	/usr/lib/x86_64-linux-gnu/libbsd.so.0	libbsd0:amd64	0.11.5-1	libbsd	0.11.5-1
libmd.so.0	/usr/lib/x86_64-linux-gnu/libmd.so.0	libmd0:amd64	1.0.4-1build1	libmd	1.0.4-1build1
EOF
SST_SKIP_CARGO_ABOUT=1 \
    SST_RUST_NOTICES_FILE="$TMP/rust-notices.txt" \
    SST_NATIVE_MANIFEST="$TMP/manifest-ok.tsv" \
    bash "$DIST/stage-licenses.sh" "$TMP/stage-manifest"
pass "manifest versions match the notice filenames"
cp "$TMP/manifest-ok.tsv" "$TMP/manifest-old.tsv"
sed -i 's/1.6.37-3build5/1.6.40-1/g' "$TMP/manifest-old.tsv"
if SST_SKIP_CARGO_ABOUT=1 \
    SST_RUST_NOTICES_FILE="$TMP/rust-notices.txt" \
    SST_NATIVE_MANIFEST="$TMP/manifest-old.tsv" \
    bash "$DIST/stage-licenses.sh" "$TMP/stage-old"; then
    fail "an old libpng notice was accepted for 1.6.40"
fi
pass "a dpkg version bump rejects the old notice"
cp "$TMP/manifest-ok.tsv" "$TMP/manifest-x.tsv"
cat >> "$TMP/manifest-x.tsv" <<'EOF'
libxcb.so.1	/lib/x86_64-linux-gnu/libxcb.so.1	libxcb1:amd64	1.14-3ubuntu3	libxcb	1.14-3ubuntu3
libxcb-randr.so.0	/lib/x86_64-linux-gnu/libxcb-randr.so.0	libxcb-randr0:amd64	1.14-3ubuntu3	libxcb	1.14-3ubuntu3
libXau.so.6	/lib/x86_64-linux-gnu/libXau.so.6	libxau6:amd64	1:1.0.9-1build5	libxau	1:1.0.9-1build5
libXdmcp.so.6	/lib/x86_64-linux-gnu/libXdmcp.so.6	libxdmcp6:amd64	1:1.1.3-0ubuntu5	libxdmcp	1:1.1.3-0ubuntu5
libexpat.so.1	/lib/x86_64-linux-gnu/libexpat.so.1	libexpat1:amd64	2.4.7-1ubuntu0.13	expat	2.4.7-1ubuntu0.13
libffi.so.8	/lib/x86_64-linux-gnu/libffi.so.8	libffi8:amd64	3.4.2-4	libffi	3.4.2-4
EOF
SST_SKIP_CARGO_ABOUT=1 \
    SST_RUST_NOTICES_FILE="$TMP/rust-notices.txt" \
    SST_NATIVE_MANIFEST="$TMP/manifest-x.tsv" \
    bash "$DIST/stage-licenses.sh" "$TMP/stage-manifest-x"
pass "manifest with the X and system libraries matches the notice filenames"
cp "$TMP/manifest-x.tsv" "$TMP/manifest-x-old.tsv"
sed -i 's/3\.4\.2-4/3.4.4-1/g' "$TMP/manifest-x-old.tsv"
if SST_SKIP_CARGO_ABOUT=1 \
    SST_RUST_NOTICES_FILE="$TMP/rust-notices.txt" \
    SST_NATIVE_MANIFEST="$TMP/manifest-x-old.tsv" \
    bash "$DIST/stage-licenses.sh" "$TMP/stage-x-old"; then
    fail "an old libffi notice was accepted for 3.4.4"
fi
pass "a libffi dpkg version bump rejects the old notice"
# A longer digit run must not match as a substring of the notice version.
cp "$TMP/manifest-ok.tsv" "$TMP/manifest-substr.tsv"
sed -i 's/1.6.37-3build5/1.6.370-1/g' "$TMP/manifest-substr.tsv"
if SST_SKIP_CARGO_ABOUT=1 \
    SST_RUST_NOTICES_FILE="$TMP/rust-notices.txt" \
    SST_NATIVE_MANIFEST="$TMP/manifest-substr.tsv" \
    bash "$DIST/stage-licenses.sh" "$TMP/stage-substr"; then
    fail "notice 1.6.37 was accepted for dpkg version 1.6.370-1"
fi
pass "a notice version is not a substring of a longer dpkg version"

# Dropping one of the new native notices must fail staging.
expat_src="$DIST/third-party/native/libexpat-2.4.7-copyright"
expat_bak="$TMP/libexpat-2.4.7-copyright"
mv "$expat_src" "$expat_bak"
restore_expat() { [[ -f "$expat_bak" ]] && mv "$expat_bak" "$expat_src"; }
trap 'restore_expat; rm -rf "$TMP"' EXIT
if SST_SKIP_CARGO_ABOUT=1 \
    SST_RUST_NOTICES_FILE="$TMP/rust-notices.txt" \
    bash "$DIST/stage-licenses.sh" "$TMP/stage-missing-expat"; then
    restore_expat
    fail "stage-licenses accepted a tree missing libexpat-2.4.7-copyright"
fi
restore_expat
trap 'rm -rf "$TMP"' EXIT
pass "a missing native notice fails stage-licenses"
