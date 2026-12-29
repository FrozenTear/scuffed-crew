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

python3 - "${repo}/Cargo.lock" "${out}/MPL-2.0-SOURCES.md" "${rust_out}" "${out}/extra" <<'PY'
import pathlib, re, sys
lock = pathlib.Path(sys.argv[1]).read_text()
out = pathlib.Path(sys.argv[2])
notices = pathlib.Path(sys.argv[3]).read_text()
extra = pathlib.Path(sys.argv[4])

# The crate list comes from the cargo-about notices, not a hardcoded set.
# A new MPL-2.0 crate shows up there and must have a vendored text.
want = []
in_mpl = False
seen_crate = False
for line in notices.splitlines():
    if line.startswith("## "):
        in_mpl = "Mozilla Public License" in line or "MPL-2.0" in line
        seen_crate = False
        continue
    if not in_mpl:
        continue
    if line.startswith("- "):
        seen_crate = True
        parts = line[2:].split()
        if len(parts) < 2:
            sys.exit(f"MPL notice line has no crate version: {line}")
        want.append((parts[0], parts[1]))
        continue
    # The license text follows the crate list. A "- " line inside that
    # text is not another crate.
    if seen_crate and line.strip():
        in_mpl = False
if not want:
    sys.exit("rust notices list no MPL-2.0 crates")
want_set = set(want)
if len(want_set) != len(want):
    sys.exit(f"rust notices repeat an MPL crate: {want}")

name_re = re.compile(r"MPL-2.0-(.+)-(\d+\.\d+\.\d+)\.txt")
shipped = {}
for path in extra.glob("MPL-2.0-*.txt"):
    match = name_re.fullmatch(path.name)
    if not match:
        sys.exit(f"cannot parse MPL notice name {path.name}")
    shipped[(match.group(1), match.group(2))] = path
if set(shipped) != want_set:
    sys.exit(
        "MPL notice files do not match the rust notices: "
        f"files {sorted(set(shipped))} notices {sorted(want_set)}"
    )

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
    if (name, ver) in want_set and ck:
        found[(name, ver)] = ck
missing = sorted(want_set - set(found))
if missing:
    sys.exit(f"Cargo.lock is missing MPL crates: {missing}")
lines = [
    "MPL-2.0 source for the crates compiled into the stat tracker.",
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
    extra/aws-lc-sys-LICENSE
    extra/webpki-roots-CCADB.txt
    extra/object_store-NOTICE.txt
    extra/rav1e-PATENTS
    extra/CDLA-Permissive-2.0.txt
    extra/io-context-NOTICE.txt
    native/tesseract-5.5.3-LICENSE
    native/tesseract-BUILD.txt
    native/leptonica-1.82.0-license.txt
    native/leptonica-BUILD.txt
    native/libpng-1.6.37-LICENSE
    native/libpng-NOTICE.txt
    native/xdotool-3.20160805.1-COPYRIGHT
    native/libxdo-NOTICE.txt
    native/xdotool-ubuntu-copyright
    native/libbsd-0.11.5-copyright
    native/libmd-1.0.4-copyright
    native/libxcb-1.14-copyright
    native/libxau-1.0.9-copyright
    native/libxdmcp-1.1.3-copyright
    native/libexpat-2.4.7-copyright
    native/libffi-3.4.2-copyright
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

# Distro sonames: the notice filename's version must appear in the dpkg
# version MANIFEST.tsv recorded. Tesseract and Leptonica are compiled here
# and recorded as built-from-source, so they have no dpkg version to compare.
# The placeholder manifest written when SST_NATIVE_MANIFEST is unset skips
# this check.
python3 - "${out}/native" "${out}/native/MANIFEST.tsv" <<'PY'
import pathlib, re, sys
native = pathlib.Path(sys.argv[1])
manifest = pathlib.Path(sys.argv[2]).read_text()
if "# no bundle manifest was passed" in manifest:
    raise SystemExit(0)
prefixes = (
    ("libpng16.so.", "libpng-"),
    ("libxdo.so.", "xdotool-"),
    ("libbsd.so.", "libbsd-"),
    ("libmd.so.", "libmd-"),
    ("libxcb.so.", "libxcb-"),
    ("libxcb-randr.so.", "libxcb-"),
    ("libXau.so.", "libxau-"),
    ("libXdmcp.so.", "libxdmcp-"),
    ("libexpat.so.", "libexpat-"),
    ("libffi.so.", "libffi-"),
)
ver_re = re.compile(r"(\d+(?:\.\d+)+)")
optional = {
    "libxcb.so.",
    "libxcb-randr.so.",
    "libXau.so.",
    "libXdmcp.so.",
    "libexpat.so.",
    "libffi.so.",
}
pins = {}
for soname_prefix, file_prefix in prefixes:
    hits = [
        path.name
        for path in native.iterdir()
        if path.is_file() and path.name.startswith(file_prefix)
    ]
    versions = []
    for name in hits:
        match = ver_re.search(name[len(file_prefix):])
        if match:
            versions.append(match.group(1))
    versions = sorted(set(versions))
    if len(versions) != 1:
        sys.exit(f"{file_prefix} notice filenames have versions {versions}")
    pins[soname_prefix] = versions[0]
rows = []
for line in manifest.splitlines():
    if not line or line.startswith("soname\t") or line.startswith("#"):
        continue
    parts = line.split("\t")
    if len(parts) < 6:
        sys.exit(f"manifest row is short: {line}")
    rows.append(parts)
for soname_prefix, version in pins.items():
    matched = [row for row in rows if row[0].startswith(soname_prefix)]
    # These come in through host libraries (Mesa libgbm, libwayland) whose
    # dependencies differ by distro, so a bundle can lack some of them.
    if not matched and soname_prefix in optional:
        continue
    if not matched:
        sys.exit(f"manifest has no {soname_prefix}* row to compare with {version}")
    def upstream(dpkg_ver):
        # Epoch is optional (`1:1.0.9-1build5`). The notice filename holds
        # the upstream version only, before the Debian revision.
        ver = dpkg_ver.split(":", 1)[-1]
        return ver.split("-", 1)[0]

    for row in matched:
        recorded = {upstream(row[3]), upstream(row[5])}
        recorded.discard("")
        recorded.discard("-")
        if version not in recorded:
            sys.exit(
                f"{row[0]} notice is {version} but manifest has "
                f"version {row[3]!r} source_version {row[5]!r}"
            )
PY
echo "staged ${out}"
