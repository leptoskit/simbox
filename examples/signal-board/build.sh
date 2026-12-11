#!/usr/bin/env bash
# Build the original guest without SDK headers, frameworks or libraries.
set -euo pipefail
output=${1:?usage: build.sh NEW-MACHO [SOURCE]}
src=$(cd -- "$(dirname -- "$0")" && pwd)
source=${2:-"$src/SignalBoard.m"}
work=$(mktemp -d -- "$(dirname -- "$output")/.signal-board.XXXXXXXX")
trap 'rm -rf -- "$work"' EXIT
"${CLANG:-clang}" -target arm64-apple-ios17.0-simulator -isysroot /dev/null -nostdinc \
    -O1 -g0 -ffreestanding -fno-stack-protector -fno-objc-arc \
    -fno-objc-convert-messages-to-runtime-calls -Wall -Wextra -Werror \
    -I"$src" -c "$source" -o "$work/guest.o"
"${LD64_LLD:-ld64.lld}" -arch arm64 -platform_version ios-simulator 17.0 17.0 \
    -no_fixup_chains -no_adhoc_codesign -o "$work/guest" "$work/guest.o" \
    "$src/runtime.tbd" "$src/uikit.tbd" "$src/foundation.tbd" "$src/system.tbd"
ln -T -- "$work/guest" "$output"
