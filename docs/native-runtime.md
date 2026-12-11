# Simbox native Linux runtime

The target is a Linux developer running an app, exercising its UI and tests, and collecting results with the Mac disconnected. The first useful proof is much smaller: a Linux CI job cross-links an original ARM64 program, loads it, executes its instructions and reports its expected result. A CLI that inventories SDKs or dispatches jobs to macOS cannot establish this property.

## First acceptance test

Use an original assembly fixture to produce a thin ARM64 Mach-O executable with LLVM on Linux. Load the declared entry point, execute a documented arithmetic subset, and return a value chosen by the fixture. Change an immediate in the fixture and check that the result changes. Reject truncated executables, invalid entry points and unsupported instructions with process failure. Keep the guest result distinct from the CLI success or failure status. The fixture needs no Apple SDK, Apple binary, network access or hardware acceleration.

This is an instruction interpreter milestone. It makes no claim about launching an app bundle, running SwiftUI, emulating a device, or beating another implementation.

## File-backed global data

LLVM links the freestanding lookup fixture for the ARM64 iOS simulator target.
Its entry function reads one word from a `const` table in a separate C
translation unit. The test links two table values and checks that identical
entry instructions return different results. The fixture disables linker
optimization hints to keep the `ADRP` and unsigned-offset `LDR Wt` sequence.

`ADRP` uses the current guest instruction's virtual address rounded down to a
4 KiB boundary. The 32-bit load can read a whole little-endian word from a
segment whose initial protections permit reads. It maps a segment's file
offset to the start of its virtual range and limits the mapping to the shorter
of its file and virtual sizes. Loads that cross a segment boundary, hit
unbacked bytes, or overflow the guest address space fail. The loader rejects
overlapping virtual ranges and ambiguous header mappings. `__PAGEZERO` stays
inaccessible and high-VM mappings are unsupported. Stores and pair transfers
use the private stack. The instruction budget and code bounds still apply.

## Delivery order and evidence

| Stage | Owned work | Evidence required before calling it supported |
|---|---|---|
| Load and execute | Mach-O validation, entry point, guest instruction semantics, CLI and Rust library | Cross-linked fixture, exact result, malformed-input checks, an offline Linux execution test |
| Run a compiled program | Guest address space, stack, branches, calls, memory, relocations as needed, and a small explicitly supported ABI | An original freestanding C program calls a function, touches memory and exits correctly on x86-64 Linux. Invalid guest accesses fail without a host memory access |
| Run an app-shaped workload | Dynamic loading and a documented starter set of framework behavior implemented for Linux | An original redistributable app bundle launches from disk, processes an event and produces expected output in Linux CI. Inventory every runtime dependency |
| Drive a visible app | First headless rendering and input, then a window, accessibility tree and capture | Scripted tap changes a visible control. Assert the accessibility state and captured pixels on a software renderer before adding GPU-specific paths |
| Exercise developer workflows | Build, install, launch and test loops, including Swift, Flutter and React Native as independently demonstrated | A separate redistributable example and end-to-end test for each claimed toolchain. A passing Swift compile alone does not establish SwiftUI or XCTest compatibility |
| Expand device and operational coverage | Per-device capabilities, lifecycle and persistence, pools, profiling, stream serving, and diagnostics | Device-specific fixtures and tests for input, display, save/restore and cleanup. Record a failing or unsupported case alongside each capability |

The upstream surface also includes full macOS VM management, host tuning, and signing or uploading builds. Track VM image, boot, standby and wake separately from the simulator. Use a disposable guest for lifecycle tests, make host mutations explicit and reversible, and exercise submission logic against test doubles before a separately authorized real upload. Keep phone, tablet, wearable, TV, spatial and multi-display support distinct. Success on one device or on the VM backend cannot establish parity for another.

## Compatibility, provenance and packaging

Record compatibility requirements as observable inputs, outputs and failure conditions. Use published interface definitions and original fixtures. Record the origin and license of any incorporated implementation, test, asset or dependency. New project code is offered under `MIT OR Unlicense`. Linux packages and CI fixtures should be reproducible without Apple SDKs, system images or proprietary frameworks. Apple's agreements and third-party engines' licenses still govern their respective software. Document any capability that depends on a separately licensed component before claiming that it is available to commercial users.

Keep the guest core usable as a Rust library. Expose the CLI as a flake package with a pinned nixpkgs input and as a `callPackage` expression for downstream projects. Prove consumption from a separate Nix expression. A merged package in NixOS/nixpkgs is a separate distribution milestone with its own PR, reviewers and package tests.

## Measuring performance

Measure load time, execution time and peak resident memory separately. Record the compiler and release profile, host CPU, architecture, workload, fixture hash, repetitions and cold or warm state. Publish medians and tail latency with identical workloads and output checks. Interpretive execution is the reference implementation. Introduce a faster execution backend only when the reference tests can validate it and profiles identify execution as the bottleneck. Claims about boot, app launch, screenshots and wake require those workflows to operate end to end. Defer comparative performance claims until both implementations can lawfully be exercised on equivalent workloads.

## References

- [Upstream public feature inventory](https://github.com/anshpay/simbox)
- [Upstream software license](https://github.com/anshpay/simbox/blob/main/LICENSE)
- [LLVM Mach-O format declarations](https://github.com/llvm/llvm-project/blob/main/llvm/include/llvm/BinaryFormat/MachO.h)
- [Apple Xcode and SDK agreement](https://www.apple.com/legal/sla/docs/xcode.pdf)
- [Rust packaging in the Nixpkgs manual](https://nixos.org/manual/nixpkgs/stable/#rust)
