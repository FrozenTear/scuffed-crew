#!/usr/bin/env bash
# Generate the Rust crate notice file with the pinned cargo-about.
#
# Usage: generate-rust-notices.sh <output-file>
set -euo pipefail

out="${1:?usage: generate-rust-notices.sh <output-file>}"
script_dir="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
repo="$(cd "${script_dir}/../../.." && pwd)"
bin_dir="$(bash "${script_dir}/fetch-cargo-about.sh")"
export PATH="${bin_dir}:${PATH}"

mkdir -p "$(dirname "${out}")"
cargo-about generate \
    --manifest-path "${repo}/crates/stat-tracker-ui/Cargo.toml" \
    --config "${script_dir}/about.toml" \
    --target x86_64-unknown-linux-gnu \
    --locked \
    --fail \
    --output-file "${out}" \
    "${script_dir}/about.hbs"
[[ -s "${out}" ]] || {
    echo "cargo-about wrote an empty file" >&2
    exit 1
}
# cargo-about prints the license title, not the SPDX id.
grep -q 'Business Source License 1.1' "${out}" || {
    echo "rust notices are missing the Business Source License" >&2
    exit 1
}
grep -q 'surrealdb 3.2.3' "${out}" || {
    echo "rust notices are missing surrealdb 3.2.3" >&2
    exit 1
}
grep -q 'Mozilla Public License' "${out}" || {
    echo "rust notices are missing the Mozilla Public License" >&2
    exit 1
}
echo "wrote ${out}"
