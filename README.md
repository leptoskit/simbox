# simbox

An experimental first milestone for running a tiny, bounded piece of an arm64
Mach-O executable on Linux. `simbox` parses a thin little-endian arm64 image,
resolves `LC_MAIN` into its executable text, and interprets a small documented
instruction subset over a private register file.

Guest bytes are only read as little-endian instruction words. Nothing is mapped
executable and no guest instruction runs on the host. No Apple software, VM, or
code signing is involved.

This is not an iOS or macOS app runner, not a full AArch64 emulator, and not a
performance project. It does not claim app compatibility, speedups, feature
parity with any other runtime, or Nixpkgs acceptance.

See the [native Linux runtime scope](docs/native-runtime.md) for the milestone
and the evidence required for later capabilities.

## Supported subset

- Thin, 64-bit, little-endian Mach-O with `MH_EXECUTE` and `CPU_TYPE_ARM64`.
- `LC_SEGMENT_64` and exactly one `LC_MAIN`.
- The loader adds the `LC_MAIN` displacement to the loaded header address
  and maps the aligned guest address to bytes in an executable segment.
  In a segment with sections, execution stays inside a marked instruction
  section such as `__TEXT,__text`. For a segment without sections, execution
  stops at the end of its file-backed mapping.
- `MOVZ` for W and X registers, with `LSL #0/#16/#32/#48` as allowed by width.
- `ADD` immediate for W and X registers, with `LSL #0` or `LSL #12`.
  Register operands are `W0`-`W30`/`X0`-`X30`; stack-pointer forms are rejected.
- Canonical `RET X30`.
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

The CLI prints the guest result from register `x0` on stdout. The shell sees
exit status `0` for successful execution or `--help`, `1` for an input or
execution failure, and `2` for invalid command-line arguments. The example
prints `x0 = 42` and exits with status `0`.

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
Linux. The LLVM fixture test skips inside the Nix sandbox when `clang` and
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
and error coverage, and, when `clang` and `ld64.lld` are present, cross-link the
textual fixture and execute the real LLVM-produced executable. CI requires both
tools to run successfully before invoking the test suite.

## Limits

- No loads, stores, branches, calls, stack, heap, relocations, dyld, syscalls,
  Objective-C, Swift, UIKit, entitlements, or code signing.
- No host memory mapping or host execution of guest bytes.
- Only the instruction subset above; other valid arm64 instructions are
  rejected, including PAC and pointer-authentication forms.
- No app, simulator, firmware, or full-ISA support, and no measured performance
  results.
- Error handling is strict by design; unusual but valid Mach-O layouts outside
  the supported shape are rejected rather than guessed at.

## License

Licensed under either of MIT or the Unlicense, at your option.
