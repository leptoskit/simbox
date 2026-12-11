---
simbox: minor
---

# Run compiled Objective-C UI tests against a live simulator app

On Linux, `simbox test --app MACHO --profile WxH@S Suite.xctest` supports synchronous button queries, taps and label assertions using the optional ARM64 UI provider. Each test method launches a fresh app window and executes its own compiled comparison and failure branch.
