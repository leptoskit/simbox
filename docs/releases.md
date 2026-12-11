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

The dispatch selects the existing tag. The workflow checks that the tag points to the merged release record and that the Cargo version matches. Each native Linux runner builds a static musl executable from that commit, extracts the archive, and checks that the binary computes 42 from the Mach-O arithmetic fixture. Publication waits for both builds. The release starts as a draft and becomes public after all three assets are uploaded and their digests match.

If a run fails, rerun the failed jobs for the same tag. A retry can finish the draft for the verified commit. If the release is already public, the job verifies the existing asset digests and completes when they match. Keep the tag fixed to the original release commit.

## Verify a download

For a release tag such as `v0.1.1`, download these assets from the corresponding release.

- `simbox-v0.1.1-x86_64-unknown-linux-musl.tar.gz`
- `simbox-v0.1.1-aarch64-unknown-linux-musl.tar.gz`
- `SHA256SUMS`

Download `SHA256SUMS` and the archive for your CPU, then run `sha256sum --check --ignore-missing SHA256SUMS` in the download directory. Extract the verified archive with `tar -xzf <archive>` and run `simbox` from the extracted directory.
