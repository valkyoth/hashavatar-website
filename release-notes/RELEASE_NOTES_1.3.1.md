# hashavatar-website 1.3.1 Release Notes

Status: release candidate

## Summary

`1.3.1` is a maintenance update for the 1.3 website. It uses the published
`hashavatar 1.3.1` renderer and preserves existing avatar URLs and WebP output.

## Changed

- Updated the Rust toolchain and container builder to `1.100.1` and refreshed
  the digest-pinned Wolfi runtime image.
- Updated the AWS SDK, OpenTelemetry, and other Cargo dependencies. Refreshed
  the GitHub Actions pins and enabled CI on the `release/1.3` branch.

## Security

- Updated `rustls` from `0.23.42` to `0.23.46`, the patched version for all
  three Dependabot alerts affecting this release line.
- Corrected the [security policy](../SECURITY.md) to identify the latest
  published `1.3.x` release as supported.

## Verification

All 75 tests, the HTTP smoke test, Clippy, dependency policy checks, and
RustSec audit passed. The pentest reviewed the changes from `v1.3.0` through
signed commit `a135d40` and reported zero exploitable vulnerabilities.
