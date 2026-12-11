---
simbox: patch
---

# Run optimized ARC integer XCTest fixtures

Run the authored Altitude XCTest suite at `-O1` and `-Os` on Linux. The XCTest interpreter supports the signed-offset ARM64 store pair used by these builds to write two 32-bit values to the guest stack.
