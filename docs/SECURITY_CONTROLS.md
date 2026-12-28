# Security Controls

This document maps the website and avatar endpoint controls to the main risks covered by the
local test and release gates.

## Runtime Controls

| Risk | Control |
| --- | --- |
| Unbounded or expensive rate-limit state | The rate limiter uses bounded `LruCache` storage for O(1) LRU updates, 65,536 buckets, and sharded locks. IPv6 clients are grouped by `/64`. Matched WebP and Open Graph requests count against their respective quotas before extraction and validation. |
| Render capacity | A 16-unit semaphore is shared by the blocking render tasks. Avatars up to 256 px cost 1 unit, up to 512 px cost 2, and larger avatars and Open Graph images cost 4 each. Busy requests get `503` with `Retry-After`. Tasks retain their permits after a response timeout until the work ends. |
| Forwarded addresses | Only configured proxy peers can supply visitor headers. The app reads `X-Forwarded-For` from right to left, stopping at the first untrusted address, including private clients. Malformed or unusable hops fall back to the peer. Single-address `CF-Connecting-IP` or `X-Real-IP` are alternatives only if the chain is absent. |
| Cloudflare origin | The direct Fluxheim profile discards inbound IP headers. The [optional profile](../CLOUDFLARE.md#origin-and-visitor-addresses) requires a dedicated client CA, trusts published edge ranges, and replaces the chain with a single resolved address. |
| Verbose internal errors | Internal errors are logged with `tracing`; clients receive a generic static 500 body. |
| Browser-side content confusion | Responses receive CSP, `Strict-Transport-Security`, `X-Content-Type-Options`, `X-Frame-Options`, `Referrer-Policy`, `Permissions-Policy`, and `Cross-Origin-Resource-Policy`; HTML responses also receive `Cross-Origin-Opener-Policy`. |
| Operational intelligence disclosure | `/metrics` is loopback-only and returns `404` to non-local peers; `/healthz` remains public for load balancers and uptime checks but only returns liveness status. |
| Public image delivery | The app generates WebP images on demand without retaining a copy. The canonical and legacy WebP routes share one rate limit. Unknown or repeated fields and queries on path-style images return non-cacheable `400` responses. URLs include the identifier and are public. |
| Oversized avatar namespace or identity input | The service caps identities at 512 bytes and namespace components at 64 bytes before rendering. Namespace components allow only ASCII letters, digits, hyphens, and underscores. |
| Oversized request bodies | Axum caps extracted bodies at 4 KiB. Telemetry rate limiting runs before JSON body extraction. Fluxheim caps forwarded requests at 4 KiB on the website route. Its 256 KiB server limit also governs upstream responses, with a 16 MiB aggregate request buffer budget. |
| Reflected error content | Client-facing `400` responses use static validation messages for parser and renderer errors instead of forwarding raw library error strings. |
| Equivalent image URLs | After validation, aliases on WebP and Open Graph routes return a same-origin `308` before acquiring render capacity. The canonical URL uses the trimmed identity, namespace and effective options. Only that URL renders. Redirects, errors and HTML use `no-store`. |
| Incorrect cached responses | The ETag covers the encoded WebP bytes using SHA-256. The [CDN cache key](../CLOUDFLARE.md) must include the entire query string. Preserve its order and encoding to the origin. |
| Browser clipboard access | Only the generator permits same-origin clipboard writes. Clipboard reads are disabled. Nonces are generated for HTML routes, and only nonced inline scripts and styles can run on those pages. |
| PII in infrastructure logs | Email-shaped identities are accepted for compatibility; callers who want less personal data in URL logs should send opaque stable ids or one-way hashes. |
| Vulnerable or incompatible dependencies | `cargo audit` and `cargo deny check` run in the standard check script and CI. |
| Plaintext backend transport | The Rustls-backed telemetry exporter requires HTTPS for remote OTLP endpoints. Plain HTTP is accepted only for loopback. URLs with credentials or fragments are rejected. |
| Mutable release inputs | GitHub actions, Docker base images, and the Fluxheim deployment image are pinned to reviewed commit SHAs and image digests. The runtime image does not install from a live package repository; its CA bundle comes from the pinned builder. Dependabot tracks Cargo, action, and Docker updates; image publishing emits SBOM and maximum provenance attestations. |

## Self-Testing

- `scripts/checks.sh` is the fast local gate for formatting, release metadata,
  documentation links, security invariants, clippy, tests, dependency policy,
  and RustSec advisories.
- `scripts/smoke_local.sh` starts the service locally, checks `/healthz`,
  renders WebP avatars, verifies cache revalidation and security headers, rejects unsupported
  algorithms/formats, and checks oversized namespace rejection.
- The optional `scripts/smoke_browser.cjs` check exercises real browser
  clipboard actions, downloads, cross-origin embedding, gallery updates,
  language navigation, and the telemetry fields. See the [README](../README.md).
- [`deploy/check-origin.sh`](../deploy/README.md#check) verifies complete
  responses through the local TLS proxy rather than relying on liveness alone.
- [`deploy/check-cloudflare-ips.py`](../deploy/check-cloudflare-ips.py) compares
  the optional profile with the current edge ranges. It never writes trust settings.
- `scripts/generate-sbom.sh` emits SPDX and CycloneDX SBOMs under
  `target/release-evidence`.
- `scripts/reproducible_build_check.sh` builds the release binary twice in
  separate target directories and compares the result.
- `scripts/stable_release_gate.sh check` runs the fast gate, local smoke, SBOM,
  and reproducibility checks. The `release` mode and image workflow additionally
  require stable crates.io sources for the three renderer packages and matching
  manifests. Enable the Wolfi test with `HASHAVATAR_WEBSITE_GATE_PODMAN=1`.
  See the [release checklist](../CONTRIBUTING.md#releasing-the-website).

## Boundaries

The API does not authenticate callers, encrypt responses, or provide abuse
protection beyond local rate limiting. A Tokio timeout cannot terminate an
already-running `spawn_blocking` render; concurrency and deployment resources
are bounded, but deployments should still use a trusted reverse proxy, TLS,
request logging controls, and infrastructure-level rate limits appropriate for
the environment.
