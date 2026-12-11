---
simbox: minor
---

# Execute integer equality tests from Xcode Simulator bundles

Run the supported Objective-C XCTest equality path directly on Linux with `simbox test --env KEY=VALUE Suite.xctest`. The guest executes its ARM64 comparison, reports both integer values and the source location on failure, and returns through its own cleanup code.
