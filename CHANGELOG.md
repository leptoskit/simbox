# Changelog

All notable changes to this project will be documented in this file.

This changelog is managed by [monochange](https://github.com/monochange/monochange).

## [0.1.1](https://github.com/leptoskit/simbox/releases/tag/v0.1.1) (2026-12-11)

### Features

- **Execute compiled ARM64 calls and stack transfers on Linux.** Cross-link freestanding C for the iOS simulator target with LLVM. The interpreter now runs conditional branches, calls, returns, and loads and stores on a private guest stack.

### Fixes

- **Ship standalone Linux binaries.** Download prebuilt Simbox executables for Linux x86_64 and aarch64 from GitHub Releases. Check the archive against the accompanying SHA-256 manifest before extracting it.
