#!/usr/bin/env bash
set -euo pipefail
umask 077
root=$(cd -- "$(dirname -- "$0")" && pwd)
repo=$(cd -- "$root/../../.." && pwd)
output=${1:?usage: build.sh NEW-DIRECTORY [clang definitions...]}
shift
mkdir -p -- "$output/CompiledUI.xctest"
output=$(cd -- "$output" && pwd)
cd -- "$root"
"${CLANG:-clang}" -target arm64-apple-ios17.0-simulator -isysroot /dev/null -nostdinc \
    -O1 -g0 -ffreestanding -fno-stack-protector -fno-objc-arc -fno-objc-exceptions \
    -fno-objc-convert-messages-to-runtime-calls -Wall -Wextra -Werror -Wno-objc-literal-conversion \
    -I"$repo/src/build_test/include" "$@" -c SignalBoardUITests.m -o "$output/Test.o"
"${LD64_LLD:-ld64.lld}" -arch arm64 -platform_version ios-simulator 17.0 17.0 \
    -bundle -objc_relative_method_lists -no_fixup_chains -no_adhoc_codesign -o "$output/CompiledUI.xctest/CompiledUI" \
    "$output/Test.o" XCTest.tbd "$repo/examples/signal-board/runtime.tbd" \
    "$repo/examples/signal-board/foundation.tbd" "$repo/examples/signal-board/system.tbd"
cp -- Info.plist "$output/CompiledUI.xctest/"
