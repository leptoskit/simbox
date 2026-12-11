---
simbox: minor
---

# Read linked ARM64 global data

Execute freestanding ARM64 guest code that uses `ADRP` and a 32-bit load to read
file-backed data. Guest image reads respect segment bounds and permissions.
Stores remain limited to the guest stack.
