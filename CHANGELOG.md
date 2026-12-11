# Changelog

All notable changes to this project will be documented in this file.

This changelog is managed by [monochange](https://github.com/monochange/monochange).

## [0.1.5](https://github.com/leptoskit/simbox/releases/tag/v0.1.5) (2026-12-11)

### Features

- **Render ARM64 simulator UI guests on Linux.** `simbox render` captures the initial window and one PNG per tap with an optional Unicorn/Cairo provider. The source-only SignalBoard example computes its layout in the guest and handles button actions on the emulated CPU.
  _Owner:_ Ifiok Jr. · _Introduced in:_ [a7fe235](https://github.com/leptoskit/simbox/commit/a7fe235f4362dbd1d616d18b49f0524bc29bf58f)
- **Execute integer equality tests from Xcode Simulator bundles.** Run the supported Objective-C XCTest equality path directly on Linux with `simbox test --env KEY=VALUE Suite.xctest`. The guest executes its ARM64 comparison, reports both integer values and the source location on failure, and returns through its own cleanup code.
  _Owner:_ Ifiok Jr. · _Introduced in:_ [35ae915](https://github.com/leptoskit/simbox/commit/35ae915493692f40068a99bfa8dd3bc7e5218faf)

### Fixes

- **Run optimized ARC integer XCTest fixtures.** Run the authored Altitude XCTest suite at `-O1` and `-Os` on Linux. The XCTest interpreter supports the signed-offset ARM64 store pair used by these builds to write two 32-bit values to the guest stack.
  _Owner:_ Ifiok Jr. · _Introduced in:_ [2aceeb4](https://github.com/leptoskit/simbox/commit/2aceeb491a882b85b64696187cdba0185c242919)

## [0.1.4](https://github.com/leptoskit/simbox/releases/tag/v0.1.4) (2026-12-11)

### Features

- **Build Objective-C test bundles from source on Linux.** Use `simbox build-test Source.m --output Suite.xctest` with Clang and Mach-O LLD to build tests without an Apple SDK. The embedded header supports scalar `XCTAssertEqual`, `XCTAssertTrue`, and `XCTAssertFalse` checks.
  _Owner:_ Ifiok Jr. · _Introduced in:_ [7a9fdaa](https://github.com/leptoskit/simbox/commit/7a9fdaa9901fdecaf40afd9aee8d69ab20826580)
- **List Objective-C test methods on Linux.** Use `simbox test --list Suite.xctest` to print test names from supported ARM64 Simulator bundles without executing guest code. Listing supports classic dyld metadata and the 64-bit chained fixups used by the Xcode 27.2 reference suite.
  _Owner:_ Ifiok Jr. · _Introduced in:_ [e5c6c96](https://github.com/leptoskit/simbox/commit/e5c6c9668a1d97669694ee8d26d2e64ac18b9eaa)

## [0.1.3](https://github.com/leptoskit/simbox/releases/tag/v0.1.3) (2026-12-11)

### Features

#### Capture legacy iOS windows in landscape

Select `--orientation landscape-left` or `--orientation landscape-right` to
capture touchHLE's landscape window on iPhone or iPad. Taps use coordinates from
the resulting 480×320 or 1024×768 window. Portrait remains the default.

- **Run bounded Objective-C logic tests on Linux.** Use `simbox test Suite.xctest` to discover and execute supported ARM64 Simulator test methods from binary metadata. Each method runs in isolation and reports passes, guest assertion diagnostics, or an explicit unsupported outcome.
#### Package the legacy capture runtime for x86-64 Linux

Use `nix run .#simbox-capture -- capture …` to capture an extracted ARMv7 app
with pinned touchHLE, redistributable fonts, and packaged display tools.

## [0.1.2](https://github.com/leptoskit/simbox/releases/tag/v0.1.2) (2026-12-11)

### Features

#### Read linked ARM64 global data

Execute freestanding ARM64 guest code that uses `ADRP` and a 32-bit load to read
file-backed data. Guest image reads respect segment bounds and permissions.
Stores remain limited to the guest stack.

- **Launch freestanding ARM64 code from iOS Simulator bundles.** Pass a flat .app directory to simbox to run its declared executable with the existing instruction budget. Bundle mode reads XML and binary property lists and requires the iOS Simulator Mach-O platform.
#### Capture legacy iOS app windows on Linux

Use a separately installed touchHLE runtime to capture 320×480 iPhone or
768×1024 iPad windows to a PNG, with optional taps in window coordinates.

### Fixes

- **Reduce execution time in the untraced ARM64 interpreter.** Select tracing once per run and inline the common instruction decoder. Traced and untraced guests retain one interpreter and the same execution budget.
- **Include third-party notices in Linux downloads.** Ship the original dependency and runtime license and copyright notices with both static Linux downloads.
- **Publish Linux binaries when a new draft takes time to appear.** Upload verified release assets using the draft ID returned by GitHub so the first publish attempt can continue while the release list is stale.

## [0.1.1](https://github.com/leptoskit/simbox/releases/tag/v0.1.1) (2026-12-11)

### Features

- **Execute compiled ARM64 calls and stack transfers on Linux.** Cross-link freestanding C for the iOS simulator target with LLVM. The interpreter now runs conditional branches, calls, returns, and loads and stores on a private guest stack.

### Fixes

- **Ship standalone Linux binaries.** Download prebuilt Simbox executables for Linux x86_64 and aarch64 from GitHub Releases. Check the archive against the accompanying SHA-256 manifest before extracting it.
