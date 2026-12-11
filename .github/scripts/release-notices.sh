#!/usr/bin/env bash
set -euo pipefail
umask 022

if [[ $# != 3 ]]; then
  echo "Usage: $0 RUST_VERSION TARGET RELEASE_DIR (run from the Cargo project root)" >&2
  exit 2
fi

rust_version=$1
target=$2
notices=$3/THIRD-PARTY-NOTICES

require_notice() {
  if [[ ! -f "$1" || ! -s "$1" ]]; then
    echo "Missing or empty release notice: $1" >&2
    exit 1
  fi
}

copy_notice() {
  require_notice "$1"
  install -Dm644 -- "$1" "$2"
}

# Cargo's platform-filtered metadata can include packages not linked into the
# final binary. Keep their notices too, without relying on a hand-maintained list.
packages=$(cargo "+$rust_version" metadata --locked --format-version 1 --filter-platform "$target" |
  jq -r '
    (.resolve.root // error("Expected to run from the release crate")) as $root
    | .packages | sort_by(.name, .version)[]
    | select(.id != $root)
    | [.name, .version, .manifest_path, (.license_file // "")] | @tsv
  ')

mkdir -p "$notices/crates"
shopt -s globstar nocaseglob nullglob
while IFS=$'\t' read -r name version manifest license_file; do
  [[ -n "$name" ]] || continue
  crate_dir=${manifest%/*}
  destination=$notices/crates/$name-$version
  mkdir "$destination"

  has_license=false
  if [[ -n "$license_file" ]]; then
    [[ "$license_file" = /* ]] || license_file="$crate_dir/$license_file"
    relative=$(realpath -m --relative-to="$crate_dir" -- "$license_file")
    if [[ "$relative" = .. || "$relative" = ../* ]]; then
      echo "Declared license file is outside the package: $name-$version" >&2
      exit 1
    fi
    copy_notice "$crate_dir/$relative" "$destination/$relative"
    has_license=true
  fi
  # Include a glob in each basename so nocaseglob also applies to bare names.
  for file in "$crate_dir"/**/{licen[cs]e,[c]opying,[u]nlicense}{,[._-]*}; do
    [[ -f "$file" && ! -L "$file" ]] || continue
    copy_notice "$file" "$destination/${file#"$crate_dir"/}"
    has_license=true
  done
  if [[ "$has_license" = false ]]; then
    echo "No license files found for $name-$version" >&2
    exit 1
  fi

  for file in "$crate_dir"/**/{[c]opyright,[n]otice,[a]uthors,[c]redits}{,[._-]*}; do
    [[ -f "$file" && ! -L "$file" ]] || continue
    copy_notice "$file" "$destination/${file#"$crate_dir"/}"
  done
  case "$name" in
    rustix | linux-raw-sys)
      for file in COPYRIGHT LICENSE-APACHE LICENSE-Apache-2.0_WITH_LLVM-exception LICENSE-MIT; do
        require_notice "$destination/$file"
      done
      ;;
  esac
done <<< "$packages"

sysroot=$(rustc "+$rust_version" --print sysroot)
rust_docs=$sysroot/share/doc/rust
rust_notices=$notices/rust-$rust_version
copy_notice "$rust_docs/COPYRIGHT-library.html" "$rust_notices/COPYRIGHT-library.html"
for file in Apache-2.0 BSD-2-Clause LLVM-exception MIT Unicode-3.0; do
  copy_notice "$rust_docs/licenses/$file.txt" "$rust_notices/licenses/$file.txt"
done
for file in LICENSE.txt libm/LICENSE.txt; do
  copy_notice "$sysroot/lib/rustlib/src/rust/library/compiler-builtins/$file" \
    "$rust_notices/compiler-builtins/$file"
done

# These native components come from the Rust release's self-contained target.
runtime_notices=${BASH_SOURCE[0]%/*}/../release-notices/$rust_version
for file in musl/COPYRIGHT llvm/CREDITS.TXT llvm/compiler-rt/LICENSE.TXT \
  llvm/compiler-rt/CREDITS.TXT llvm/libunwind/LICENSE.TXT; do
  copy_notice "$runtime_notices/$file" "$notices/$file"
done
