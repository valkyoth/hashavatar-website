# Contributing

Thanks for helping improve `hashavatar-website`.

## Development

Use the Rust version in [rust-toolchain.toml](rust-toolchain.toml). The
[quick start](README.md#quick-start) explains the sibling checkout for local
renderer trials. Install the versions of `cargo-deny`, `cargo-audit` and
`cargo-sbom` listed in [CI](.github/workflows/ci.yml).

```bash
scripts/checks.sh
scripts/smoke_local.sh
```

## Pull Requests

- Keep changes focused and explain the user-visible behavior.
- Add or update tests when rendering behavior, encoders, parsing, or public API types change.
- Do not add bundled avatar art, stock assets, or generated binary assets without prior discussion.
- Preserve deterministic output unless the change is explicitly a visual-version change.

## Visual Stability

The website delegates deterministic rendering to `hashavatar`. Changes to request
normalization, namespace handling, cache keys, style options, or encoder
selection can still affect downstream users. Document intentional output or URL
contract changes in the release notes.

## Releasing the Website

This repository is an application. Never publish it to crates.io. The website
package version and the renderer dependency are separate: for the 2.0.0
trial, the website uses the local `hashavatar 2.0.0-beta.1` checkout. Run
`scripts/stable_release_gate.sh check` for local trials.

Once the stable renderer is published:

1. Replace the local `hashavatar` entry in both [Cargo.toml](Cargo.toml) and
   [Cargo.toml.split-template](Cargo.toml.split-template) with the registry pin:

   ```toml
   hashavatar = { version = "=2.0.0", default-features = false, features = ["webp"] }
   ```

2. Run `cargo check` to refresh the lockfile. Inspect the diff, including the
   registry sources and checksums for `hashavatar`, `hashavatar-core` and
   `hashavatar-formats`. Do not change the artwork namespace or URL paths.
3. Run the production checks from a clean checkout without the sibling crate:

   ```bash
   HASHAVATAR_WEBSITE_GATE_PODMAN=1 scripts/stable_release_gate.sh release
   cargo build --locked
   node --test scripts/smoke_browser.cjs
   ```

   The [browser test prerequisites](README.md#testing-and-release-evidence)
   include Chrome and Playwright. The release gate rejects local or
   prerelease renderer packages, and the Podman test runs the Wolfi image.
4. Compare representative images, downloads, public URLs and cache responses
   with the local trial. Complete the final security review on the registry
   build. Verify the [release notes](release-notes/RELEASE_NOTES_2.0.0.md)
   and wait for CI and CodeQL on the exact commit before signing a version tag.
5. After tagging, verify the GHCR image, [origin](deploy/README.md#check)
   and [edge cache](CLOUDFLARE.md). Do not reuse a published tag.
