#!/usr/bin/env bash
# Fill <stage>/share/licenses/scuffed-stat-tracker/ for the release tarball.
#
# Usage: stage-licenses.sh <stage-dir>
# Env:
#   SST_RUST_NOTICES_FILE   prebuilt cargo-about output (the release job)
#   SST_NATIVE_MANIFEST     TSV from record-bundled-manifest.sh (optional)
#   SST_SKIP_CARGO_ABOUT=1  do not download cargo-about; notices file required
set -euo pipefail

stage="${1:?usage: stage-licenses.sh <stage-dir>}"
script_dir="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
repo="$(cd "${script_dir}/../../.." && pwd)"
src="${script_dir}/third-party"
out="${stage}/share/licenses/scuffed-stat-tracker"

mkdir -p "${out}/rust" "${out}/native" "${out}/fonts" "${out}/tessdata" "${out}/extra"

install -m644 "${repo}/LICENSE-MIT" "${out}/LICENSE-MIT"
install -m644 "${repo}/LICENSE-APACHE" "${out}/LICENSE-APACHE"
cp -a "${src}/native/." "${out}/native/"
cp -a "${src}/fonts/." "${out}/fonts/"
cp -a "${src}/tessdata/." "${out}/tessdata/"
cp -a "${src}/extra/." "${out}/extra/"
install -m644 "${src}/THIRD-PARTY-LICENSES" "${out}/THIRD-PARTY-LICENSES"

if [[ -n "${SST_NATIVE_MANIFEST:-}" ]]; then
    [[ -s "${SST_NATIVE_MANIFEST}" ]] || {
        echo "native manifest is missing: ${SST_NATIVE_MANIFEST}" >&2
        exit 1
    }
    install -m644 "${SST_NATIVE_MANIFEST}" "${out}/native/MANIFEST.tsv"
else
    printf '%s\n' 'soname	path	package	version	source_package	source_version' \
        > "${out}/native/MANIFEST.tsv"
    printf '%s\n' '# no bundle manifest was passed to stage-licenses.sh' \
        >> "${out}/native/MANIFEST.tsv"
fi

rust_out="${out}/rust/THIRD-PARTY-LICENSES"
if [[ -n "${SST_RUST_NOTICES_FILE:-}" ]]; then
    [[ -s "${SST_RUST_NOTICES_FILE}" ]] || {
        echo "rust notices file is missing: ${SST_RUST_NOTICES_FILE}" >&2
        exit 1
    }
    install -m644 "${SST_RUST_NOTICES_FILE}" "${rust_out}"
elif [[ "${SST_SKIP_CARGO_ABOUT:-}" == 1 ]]; then
    echo "SST_SKIP_CARGO_ABOUT=1 requires SST_RUST_NOTICES_FILE" >&2
    exit 1
else
    bash "${script_dir}/generate-rust-notices.sh" "${rust_out}"
fi

python3 - "${repo}/Cargo.lock" "${out}/MPL-2.0-SOURCES.md" <<'PY'
import pathlib, sys
lock = pathlib.Path(sys.argv[1]).read_text()
out = pathlib.Path(sys.argv[2])
want = {
    ("cssparser", "0.38.0"),
    ("dtoa-short", "0.3.5"),
    ("option-ext", "0.2.0"),
}
found = {}
for block in lock.split("[[package]]"):
    name = ver = ck = None
    for line in block.splitlines():
        if line.startswith("name = "):
            name = line.split("=", 1)[1].strip().strip('"')
        elif line.startswith("version = ") and ver is None:
            ver = line.split("=", 1)[1].strip().strip('"')
        elif line.startswith("checksum = "):
            ck = line.split("=", 1)[1].strip().strip('"')
    if (name, ver) in want and ck:
        found[(name, ver)] = ck
missing = sorted(want - set(found))
if missing:
    sys.exit(f"Cargo.lock is missing MPL crates: {missing}")
lines = [
    "MPL-2.0 source for the three crates compiled into the stat tracker.",
    "Unmodified. Each file below is the crate's own license text.",
    "",
]
for name, ver in sorted(found):
    ck = found[(name, ver)]
    lines.append(f"{name} {ver}")
    lines.append(f"  checksum sha256 {ck}")
    lines.append(f"  https://crates.io/crates/{name}/{ver}")
    lines.append(
        f"  https://static.crates.io/crates/{name}/{name}-{ver}.crate"
    )
    lines.append("")
out.write_text("\n".join(lines) + "\n")
PY

required=(
    THIRD-PARTY-LICENSES
    LICENSE-MIT
    LICENSE-APACHE
    MPL-2.0-SOURCES.md
    rust/THIRD-PARTY-LICENSES
    extra/LICENSE-SurrealDB-BUSL-1.1
    extra/LICENSE-surrealdb-protocol-BUSL-1.1
    extra/MPL-2.0-cssparser-0.38.0.txt
    extra/MPL-2.0-dtoa-short-0.3.5.txt
    extra/MPL-2.0-option-ext-0.2.0.txt
    extra/aws-lc-LICENSE
    extra/object_store-NOTICE.txt
    extra/rav1e-PATENTS
    extra/CDLA-Permissive-2.0.txt
    extra/io-context-NOTICE.txt
    native/tesseract-5.5.3-LICENSE
    native/tesseract-BUILD.txt
    native/leptonica-1.82.0-license.txt
    native/leptonica-BUILD.txt
    native/libpng-1.6.37-LICENSE
    native/xdotool-3.20160805.1-COPYRIGHT
    native/libbsd-0.11.5-copyright
    native/libmd-1.0.4-copyright
    native/MANIFEST.tsv
    fonts/OFL-1.1.txt
    fonts/urbanist-OFL.txt
    fonts/cantarell-NOTICE.txt
    fonts/iced-icons-NOTICE.txt
    fonts/koverwatch-NOTICE.txt
    tessdata/NOTES.txt
)
for rel in "${required[@]}"; do
    [[ -s "${out}/${rel}" ]] || {
        echo "license bundle is missing ${rel}" >&2
        exit 1
    }
done
grep -q 'Business Source License 1.1' "${out}/extra/LICENSE-SurrealDB-BUSL-1.1"
grep -q 'Business Source License 1.1' "${out}/extra/LICENSE-surrealdb-protocol-BUSL-1.1"
grep -q 'Mozilla Public License Version 2.0' "${out}/extra/MPL-2.0-cssparser-0.38.0.txt"
cmp -s "${repo}/crates/stat-tracker-ui/fonts/OFL.txt" "${out}/fonts/urbanist-OFL.txt" || {
    echo "urbanist OFL text does not match crates/stat-tracker-ui/fonts/OFL.txt" >&2
    exit 1
}
grep -q 'Copyright 2024 The Urbanist Project Authors' "${out}/fonts/urbanist-OFL.txt"
grep -q 'libbsd.so.0' "${out}/THIRD-PARTY-LICENSES"
grep -q 'libmd.so.0' "${out}/THIRD-PARTY-LICENSES"
grep -q 'License: unconfirmed' "${out}/fonts/koverwatch-NOTICE.txt"
grep -q 'cssparser 0.38.0' "${out}/MPL-2.0-SOURCES.md"
grep -q 'libjbig' "${out}/THIRD-PARTY-LICENSES"
if grep -q 'libjbig.so' "${out}/native/MANIFEST.tsv"; then
    echo "native manifest still lists libjbig" >&2
    exit 1
fi
echo "staged ${out}"
