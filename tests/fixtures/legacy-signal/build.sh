#!/usr/bin/env bash
set -euo pipefail

if [[ $# != 1 ]]; then
  echo "Usage: build.sh <output-directory>" >&2
  exit 2
fi
source_dir=$(cd -- "$(dirname -- "$0")" && pwd)
mkdir -p -- "$1"
out_dir=$(cd -- "$1" && pwd)
work=$(mktemp -d)
trap 'rm -rf -- "$work"' EXIT
mkdir -- "$work/Signal.app"
cd -- "$work"

: "${CLANG:=clang}"
: "${LLVM_OBJCOPY:=llvm-objcopy}"
: "${MACHO_LLD:=lld-13}"
common=(--target=armv7-apple-ios3.0 -marm)

link() {
  LD_LIBRARY_PATH="${MACHO_LLD_LIBRARY_PATH-${LD_LIBRARY_PATH-}}" \
    "$MACHO_LLD" -flavor darwinold -arch armv7 -iphoneos_version_min 3.0 -sdk_version 3.0 "$@"
}

# These link-time symbol declarations are generated locally and left behind in
# the temporary directory. touchHLE provides the implementations at runtime.
stub() {
  local filename=$1 install_name=$2
  shift 2
  for symbol in "$@"; do
    printf '.data\n.globl %s\n.p2align 2\n%s: .long 0\n' "$symbol" "$symbol"
  done > "$filename.s"
  "$CLANG" "${common[@]}" -c "$filename.s" -o "$filename.o"
  link -dylib -undefined dynamic_lookup -install_name "$install_name" "$filename.o" -o "$filename"
}
stub UIKit /System/Library/Frameworks/UIKit.framework/UIKit \
  '_OBJC_CLASS_$_UIScreen' '_OBJC_CLASS_$_UIWindow' '_OBJC_CLASS_$_UIButton' \
  '_OBJC_CLASS_$_UIColor' _UIApplicationMain
stub Foundation /System/Library/Frameworks/Foundation.framework/Foundation \
  '_OBJC_CLASS_$_NSString' '_OBJC_CLASS_$_NSObject' '_OBJC_METACLASS_$_NSObject'
stub libobjc.A.dylib /usr/lib/libobjc.A.dylib _objc_msgSend _objc_msgSend_stret __objc_empty_cache
stub libSystem.B.dylib /usr/lib/libSystem.B.dylib dyld_stub_binder

"$CLANG" "${common[@]}" -O1 -fno-stack-protector -ffreestanding -fno-objc-arc \
  -fno-objc-exceptions -c "$source_dir/Signal.m" -o Signal-full.o
# The legacy LLD crashes while synthesizing the optional Objective-C image flags.
"$LLVM_OBJCOPY" --remove-section=__DATA,__objc_imageinfo Signal-full.o Signal.o
link -e _main Signal.o UIKit Foundation libobjc.A.dylib libSystem.B.dylib -o Signal.app/Signal
cp -- "$source_dir/Info.plist" Signal.app/Info.plist
mkdir -- "$out_dir/Signal.app"
mv -- Signal.app/Signal Signal.app/Info.plist "$out_dir/Signal.app/"
printf '%s\n' "$out_dir/Signal.app"
