---
simbox: minor
---

# Build Objective-C test bundles from source on Linux

Use `simbox build-test Source.m --output Suite.xctest` with Clang and Mach-O LLD to build tests without an Apple SDK. The embedded header supports scalar `XCTAssertEqual`, `XCTAssertTrue`, and `XCTAssertFalse` checks.
