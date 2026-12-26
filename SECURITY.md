# Security Policy

## Supported Versions

Security fixes target the latest published website release. The
[`release/1.3` branch](https://github.com/valkyoth/hashavatar-website/tree/release/1.3)
is retained for 1.3.x security fixes during the transition to 2.0.0.
Local renderer trials are not production releases. Older lines are unsupported.

## Reporting a Vulnerability

Please report security issues privately through GitHub Security Advisories for:

`https://github.com/valkyoth/hashavatar-website/security/advisories/new`

If GitHub advisories are unavailable, open a minimal public issue that asks for a private contact path without disclosing exploit details.

## Scope

Relevant security issues include:

- panics or resource exhaustion from untrusted avatar parameters
- unsafe image output or encoding behavior
- vulnerable dependency paths
- license or provenance concerns that affect safe redistribution

Include the website version from `/docs/openapi.json`, renderer version from
`Cargo.lock` if known, reproduction steps and any known mitigations.
Use a synthetic public ID in examples rather than personal data or private URLs.

## Security Checks

CI runs formatting, release metadata validation, documentation link checks,
security invariant checks, clippy, tests, `cargo deny check`, `cargo audit`, a
local runtime smoke test, SBOM generation, and reproducible release build
checks. GitHub CodeQL default setup is enabled in repository security settings;
do not add a repo-level CodeQL workflow unless default setup is disabled first.

See [Security Controls](docs/SECURITY_CONTROLS.md) for the service-specific control map.
