# simbox

Simbox runs freestanding ARM64 iOS Simulator programs on Linux. Its Rust
interpreter supports function calls, stack variables and reads from linked
constants. The test fixtures build with Linux Clang and LLD without an Apple SDK.
See the [native runtime scope](docs/native-runtime.md) for the supported ABI.

For legacy ARMv7 iOS apps, `simbox capture` uses touchHLE to send taps and
save the app window as a PNG. The x86-64 Linux capture package includes the runtime.

Use `simbox test Suite.xctest` on Linux to run a small profile of compiled
Objective-C logic tests. It reports each method, including guest-provided
assertion diagnostics. [Build and run the XCTest fixture](docs/xctest.md)

## Supported freestanding subset

- Thin, 64-bit, little-endian Mach-O with `MH_EXECUTE` and `CPU_TYPE_ARM64`.
- `LC_SEGMENT_64` and exactly one `LC_MAIN`.
- The loader adds the `LC_MAIN` displacement to the loaded header address
  and maps the aligned guest address to bytes in an executable segment.
  In a segment with sections, execution stays inside a marked instruction
  section such as `__TEXT,__text`. For a segment without sections, execution
  stops at the end of its file-backed mapping.
- `MOVZ` for W and X registers, with `LSL #0/#16/#32/#48` as allowed by width.
- Immediate `ADD` for W and X registers and immediate `SUB` for X registers,
  including stack-pointer forms.
- `ADRP` computes a guest virtual address from the current instruction's 4 KiB
  page and a signed page displacement.
- PC-relative `BL`, 32-bit `CBZ`, and canonical `RET X30`. Calls and branches
  stay within the selected code region.
- A private 64 KiB stack. The 32-bit `LDR`/`STR` forms use unsigned scaled
  offsets. `LDR` can also read file-backed bytes in readable segments.
  Stores and 64-bit `LDP`/`STP` with signed offsets and no writeback use the stack.
- 32-bit register writes zero-extend, and 32-bit addition wraps.
- A default budget of 1024 instructions.

Fat/universal, 32-bit, big-endian, non-executable, other-CPU, and truncated
inputs are rejected, as are malformed or duplicate load commands, missing
`LC_MAIN`, invalid or unaligned entry offsets, unsupported instruction words,
partial instructions, fallthrough, and budget exhaustion. Errors carry the file
offset and a description.

## Build and run on Linux

Building from source uses Rust. Producing the fixture also uses `clang` and
the Mach-O linker `ld64.lld`.

```sh
mkdir -p target/fixtures
clang --target=arm64-apple-macos11 -fuse-ld=lld -nostdlib \
  -Wl,-e,_main -Wl,-platform_version,macos,11.0,11.0 \
  tests/fixtures/movz_add_ret.s -o target/fixtures/movz_add_ret

cargo run -- --trace target/fixtures/movz_add_ret
```

With a current LLVM cross-linker the result is:

```text
entry 0x2a0 in __TEXT,__text (text ends 0x2ac)
  0x2a0  movz w0, #0x5
  0x2a4  add w0, w0, #0x25
  0x2a8  ret
3 steps; x0 = 42 (0x2a)
```

The entry offset comes from the linker and may differ between LLVM versions.
Generated binaries live under `target/` and are never committed. The textual
fixture is [tests/fixtures/movz_add_ret.s](tests/fixtures/movz_add_ret.s).

For freestanding programs, the CLI prints register `x0` on stdout. The shell
sees exit status `0` for successful execution or `--help`, `1` for an input or
execution failure, and `2` for invalid command-line arguments. The example
prints `x0 = 42` and exits with status `0`.

### iOS Simulator bundles

Run `simbox --trace ./Guest.app` to launch a flat iOS Simulator bundle on
Linux. Simbox reads `CFBundleExecutable` from the root `Info.plist` (XML or
binary). Both the plist and the named executable must be regular files in the
bundle root. The executable must be a thin ARM64 Mach-O with an iOS Simulator
`LC_BUILD_VERSION` platform. Device builds, other platforms, and executables
without a simulator declaration are rejected in bundle mode. Raw Mach-O files
can still be passed directly without a platform check.

Bundle mode launches the same freestanding guest code as raw Mach-O mode.
The SDK-free
acceptance test assembles a bundle around the LLVM-linked
[freestanding C fixture](tests/fixtures/stack_call.c).

## Legacy iOS capture on Linux

On x86-64 Linux with Nix flakes enabled, use the optional capture package from
a checkout of this repository:

```sh
nix run .#simbox-capture -- capture \
  --device iphone --tap 160,232 --output capture.png /path/to/Example.app
```

Use an extracted ARMv7 `.app` supported by touchHLE. The [capture guide](docs/legacy-capture.md)
covers manual setup and includes [phone and tablet screenshots](docs/legacy-capture.md#signal-screenshots)
alongside the [SDK-free fixture recipe](docs/legacy-capture.md#build-and-capture-the-sdk-free-fixture).

## Library

```rust
let bytes = std::fs::read(path)?;
let program = simbox::Program::load(&bytes)?;
let execution = program.execute()?;
println!("x0 = {}", execution.return_value);
```

`Program::load` validates the image, `Program::execute` uses a 1024-step
budget, and `Program::execute_with` accepts custom `RunOptions` and an
instruction trace callback.

## Nix

On x86-64 or ARM64 Linux with flakes enabled, run an existing Mach-O file
directly from the GitHub flake:

```sh
nix run github:leptoskit/simbox -- --trace ./program.macho
```

The reusable package expression is
[nix/default.nix](nix/default.nix), consumed with
`pkgs.callPackage ./nix/default.nix {}`.

```sh
nix build .#default
nix flake check
nix develop
nix run . -- --trace target/fixtures/movz_add_ret
```

The flake exposes `packages.<system>.default`/`simbox` and checks for the
package, `cargo fmt --check`, and `cargo clippy --all-targets -- -D warnings` on
Linux. The LLVM fixture tests skip inside the Nix sandbox when `clang` and
`ld64.lld` are unavailable; the hand-built Mach-O tests still run.

In an uncommitted checkout, use `path:$PWD` (for example
`nix flake check path:$PWD`) because Nix ignores untracked files in a Git
working tree.

## Verification

```sh
cargo fmt --check
mbx clippy --all-targets -- -D warnings
mbx test --all-targets
```

Portable equivalents are `cargo clippy --all-targets -- -D warnings` and
`cargo test --all-targets`. The tests build synthetic Mach-O images for parser
and error coverage. When `clang` and `ld64.lld` are present, they cross-link the
source fixtures and execute the LLVM-produced binaries. CI requires both
tools to run successfully before invoking the test suite.

## Freestanding execution limits

- Image reads must fit in one segment's file-backed virtual range and have
  read permission in its initial protections. Unbacked bytes and guest
  writes to image segments are unsupported.
- Freestanding programs have a private stack and can read mapped constants.
  Heap allocation, dynamic loading, system calls and framework calls are unsupported in this mode.
- No host memory mapping or host execution of guest bytes.
- Only the instruction subset above; other valid arm64 instructions are
  rejected, including PAC and pointer-authentication forms.
- Firmware and the full AArch64 ISA are outside the runtime's scope.
- Error handling is strict by design; unusual but valid Mach-O layouts outside
  the supported shape are rejected rather than guessed at.

## License

Licensed under either of MIT or the Unlicense, at your option.
