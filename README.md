# simbox

Simbox runs freestanding ARM64 Mach-O executables and iOS Simulator `.app`
bundles on Linux. Its Rust interpreter supports function calls, stack variables
and reads from linked constants. For the supported ABI, see the
[native runtime scope](docs/native-runtime.md).

## Install and quick start

### Linux release downloads

The [latest GitHub Release](https://github.com/leptoskit/simbox/releases/latest)
ships standalone musl binaries for x86-64 (`x86_64`) and ARM64 (`aarch64`).
Run this in an empty directory, using the tag from the release you want.

```sh
version=v0.1.5
archive="simbox-$version-$(uname -m)-unknown-linux-musl.tar.gz"
base="https://github.com/leptoskit/simbox/releases/download/$version"

curl -fLO "$base/$archive" &&
  curl -fLO "$base/SHA256SUMS" &&
  sha256sum --check --ignore-missing SHA256SUMS &&
  tar -xzf "$archive" &&
  "./${archive%.tar.gz}/simbox" --help
```

`--help` prints the version and available commands. To run a guest, replace
`--help` with `--trace ./program.macho` or `--trace ./Guest.app`. The
[arithmetic fixture](#build-and-run-on-linux) gives you a guest to try without
an Apple SDK.

### Nix

With flakes enabled on x86-64 or ARM64 Linux, run the core CLI directly from
the default branch on GitHub.

```sh
nix run github:leptoskit/simbox -- --help
```

To use Simbox in another flake, select the package for each Linux system. This
minimal flake makes Simbox its default package on both architectures.

```nix
{
  inputs.simbox.url = "github:leptoskit/simbox";

  outputs = { self, simbox }: {
    packages.x86_64-linux.default = simbox.packages.x86_64-linux.simbox;
    packages.aarch64-linux.default = simbox.packages.aarch64-linux.simbox;
  };
}
```

Save this as `flake.nix` and stage it if you use Git. Run `nix flake lock`
and commit `flake.lock` to pin the revision. Run `nix run . -- --help`
from the consuming flake.

### Legacy iOS capture on Linux

On x86-64 Linux, the optional `simbox-capture` package in the GitHub flake
supplies touchHLE and its graphics dependencies. Use it with an extracted
ARMv7 `.app` supported by touchHLE.

```sh
nix run github:leptoskit/simbox#simbox-capture -- capture \
  --device iphone --tap 160,232 --output capture.png /path/to/Example.app
```

The standalone release binary supports capture with a separately installed touchHLE
runtime and graphics tools. The [capture guide](docs/legacy-capture.md) covers
manual setup and includes [phone and tablet screenshots](docs/legacy-capture.md#signal-screenshots)
and an [SDK-free fixture recipe](docs/legacy-capture.md#build-and-capture-the-sdk-free-fixture).

### ARM64 simulator UI on Linux

Starting with v0.1.5, the Linux release includes
`simbox render --profile 393x852@3 --output frames Guest` for supported ARM64
Simulator guests. Rendering requires a separately installed Unicorn/Cairo
provider. Each `--tap X,Y` adds a frame after input at framebuffer pixel
coordinates. The [ARM64 UI guide](docs/arm64-ui.md) shows how to build the
provider from source and replay the SDK-free SignalBoard example on phone and
tablet profiles.

## Experimental XCTest support

Starting with v0.1.3, `simbox test Suite.xctest` runs a narrow profile of
synchronous Objective-C logic tests in flat ARM64
iOS Simulator bundles and reports each method with guest-provided assertion
diagnostics.
Starting with v0.1.4, `simbox build-test` builds these bundles on Linux with
Clang and Mach-O LLD, and `simbox test --list` lists methods in supported
bundles without executing them. Run these commands from the repository root
with `simbox` on your `PATH`.

```sh
simbox build-test examples/ReadingTests.m --output build/Seven.xctest
simbox test --list build/Seven.xctest
simbox test build/Seven.xctest
```

Starting with v0.1.5, the native Rust runner on Linux executes the verified
Xcode 27.2 ARM64 Simulator reference suite for synchronous Objective-C integer
equality. Supply a supported `.xctest` bundle and pass guest environment values
with `--env KEY=VALUE`. On an equality failure the runner reports both integer
operands and the source location. The source tree includes the independently
authored Altitude fixture, verified at `-O1` and `-Os`.

[Build and run the example and see the supported assertions](docs/xctest.md)

In a build from this source checkout, the optional Linux UI provider also supports
`simbox test --app SignalBoard --profile 393x852@3 CompiledUI.xctest`. The compiled
test finds a button by its label, taps it, and checks its updated label in the
same guest window. [Build and run the UI test](docs/xctest.md#test-a-live-app-window-on-linux)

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

## Develop with Nix

The reusable package expression is
[nix/default.nix](nix/default.nix), consumed with
`pkgs.callPackage ./nix/default.nix {}`.

```sh
nix build .#default
nix flake check
nix develop
nix run . -- --trace target/fixtures/movz_add_ret
```

The flake checks the package, `cargo fmt --check`, and
`cargo clippy --all-targets -- -D warnings` on Linux. The LLVM fixture tests
skip inside the Nix sandbox when `clang` and `ld64.lld` are unavailable. The
hand-built Mach-O tests still run.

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

Simbox's independently written Rust code is available under the [MIT License](LICENSE-MIT)
or [the Unlicense](LICENSE-UNLICENSE), at your option. The Linux release
archives include both license files and dependency and runtime notices in
`THIRD-PARTY-NOTICES/`.
