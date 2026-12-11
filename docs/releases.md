# Releasing Simbox

Simbox publishes standalone Linux binaries on GitHub Releases. Cargo provides the version for the binary and the Nix package. Monochange uses pending changesets to bump the version, generate the changelog, and prepare the release record.

## Prepare the release PR

Use Monochange 0.25.0 or later. Start a release branch from the latest `main` with a clean working tree. Include a changeset with each releasable change. The preview combines pending changesets and identifies the version and tag to publish.

```sh
monochange step validate
monochange preview --diff
monochange prepare --release-json
git status --short
```

Review the changes to `Cargo.toml`, `Cargo.lock`, `CHANGELOG.md`, the consumed changesets, and the new `.monochange/releases/<id>/release.json`. Commit these together in the release PR. Keep the generated record in Git so the tag and release notes can be verified. Let CI finish and squash-merge the release PR to `main`.

## Build and publish

Fetch `main` and set `release_commit` to the SHA produced by merging the release PR. Monochange verifies that the commit contains the release record and is reachable from `main` before creating the stable `vMAJOR.MINOR.PATCH` tag.

```sh
git fetch origin main --tags
monochange step tag-release --from "$release_commit" --dry-run
monochange step tag-release --from "$release_commit"
release_tag=$(git describe --tags --exact-match "$release_commit")
gh workflow run release.yml --ref main -f tag="$release_tag"
```

The dispatch selects the existing tag. The workflow checks that the tag points to the merged release record and that the Cargo version matches. Each native Linux runner checks out that commit for the static musl build and its smoke fixtures. It extracts the archive and checks that the binary computes 42 from the Mach-O arithmetic fixture. With an empty `PATH`, the extracted binary also runs SDK-free arm64 iOS Simulator XCTest bundles. The compiled `Altitude.m` bundle checks exact test discovery, isolation between host and guest `SUMMIT` values, and an integer assertion diagnostic with both operands and its source line. The smoke tests check exit statuses for passing tests, assertion failure with a passing control, and instruction budget exhaustion. Publication waits for both builds. The release starts as a draft and becomes public after all three assets are uploaded and their digests match.

Each archive keeps Simbox's `LICENSE-MIT` and `LICENSE-UNLICENSE` beside the executable. The choice applies to Simbox's own code. `THIRD-PARTY-NOTICES/` carries the original notices for the packages in Cargo's locked, platform-filtered metadata, the Rust standard library and compiler builtins, LLVM's startup objects and unwinder, and musl libc. The build fails if a dependency has no license file or a required notice is missing, and checks the extracted archive against the staged files.

When updating the release Rust toolchain, review the new Rust distribution's standard library and `rust-src` notices and refresh the versioned native notices under `.github/release-notices/`. For Rust 1.96.0, the musl notice is the upstream `COPYRIGHT` file, taken from the source archive with SHA-256 `a9a118bbe84d8764da0ea0d28b3ab3fae8477fc7e4085d90102b8596fc7c75e4`. The LLVM files carry the license and attribution texts for compiler-rt and libunwind from Rust's pinned LLVM revision. [musl 1.2.5 source archive](https://musl.libc.org/releases/musl-1.2.5.tar.gz) · [Rust's LLVM revision](https://github.com/rust-lang/llvm-project/tree/1cb4e3833c1919c2e6fb579a23ac0e2b22587b7e)

If a run fails, rerun its failed jobs so the workflow and tagged fixtures stay paired. A retry can finish the draft for the verified commit. If the release is already public, the job verifies the existing asset digests and completes when they match. Keep the tag fixed to the original release commit.

## Verify a download

For a release tag such as `v0.1.1`, download these assets from the corresponding release.

- `simbox-v0.1.1-x86_64-unknown-linux-musl.tar.gz`
- `simbox-v0.1.1-aarch64-unknown-linux-musl.tar.gz`
- `SHA256SUMS`

Download `SHA256SUMS` and the archive for your CPU, then run `sha256sum --check --ignore-missing SHA256SUMS` in the download directory. Extract the verified archive with `tar -xzf <archive>` and run `simbox` from the extracted directory.
