#!/usr/bin/env bash
# Build the source-only fixture with a Linux cross-toolchain. -x strips local symbols.
set -eu
out=${1:?usage: build.sh OUTPUT_DIRECTORY [clang definitions...]}
shift
mkdir -p "$out/Probe.xctest"
src=$(dirname "$0")
source=Cases.m
arc=-fno-objc-arc
fixups=-no_fixup_chains
opt=-Os
if [[ ${1:-} == --modern ]]; then
    shift
    source=Altitude.m
    arc=-fobjc-arc
    fixups=-fixup_chains
    opt=-O0
elif [[ ${1:-} == --chained ]]; then
    shift
    source=Discovery.m
    arc=-fobjc-arc
    fixups=-fixup_chains
fi
clang -target arm64-apple-ios15.0-simulator -nostdinc -Wall -Wextra -Werror \
    "$opt" "$arc" -fno-objc-exceptions -fno-stack-protector "$@" \
    -c "$src/$source" -o "$out/Cases.o"
ld64.lld -arch arm64 -platform_version ios-simulator 15.0 15.0 \
    -bundle -undefined dynamic_lookup "$fixups" -no_adhoc_codesign -objc_relative_method_lists -x \
    -o "$out/Probe.xctest/Probe" "$out/Cases.o"
cp "$src/Info.plist" "$out/Probe.xctest/Info.plist"
