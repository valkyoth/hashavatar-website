# Deploying With Fluxheim

This folder contains a Podman Compose deployment for `hashavatar.app` 2.0.0.
The standalone build uses `hashavatar 2.0.0` from crates.io. Run
`scripts/validate-release-metadata.sh release` from the repository root to
verify the renderer sources and matching manifests before deployment.

It runs two containers on one private network:

- `hashavatar`: builds this repository with the Wolfi runtime image from
  `../Dockerfile` and listens internally on port `8080`.
- `fluxheim`: runs the digest-pinned
  `ghcr.io/valkyoth/fluxheim:v1.8.3-wolfi` image, publishes ports
  `80` and `443`, terminates TLS, redirects HTTP to HTTPS, redirects
  `www.hashavatar.app` to `hashavatar.app`, and proxies traffic to
  `hashavatar:8080`.

The app uses the direct peer IP for rate limiting by default. The compose file
sets `HASHAVATAR_TRUSTED_PROXIES=10.89.42.0/24` and pins the private network to
that subnet so the app only honors `X-Forwarded-For` style headers from the
Fluxheim network. Do not expose the app container port directly to the internet.
Keep this trusted-proxy range aligned with the private proxy network; widening it
can let untrusted peers inflate rate-limit key cardinality.
The application returns 404 for `/metrics` from the separate proxy container.
If you change to a same-host proxy on loopback, explicitly block `/metrics`
at the gateway.

The app container is hardened for the expected runtime shape: read-only root
filesystem, no new privileges, all Linux capabilities dropped, a small `/tmp`
tmpfs, and CPU, memory, PID, and file-descriptor ceilings. Fluxheim has separate
resource ceilings. Tune these values with production load tests rather than
removing them.

The deployment image, build image, runtime image, and GitHub actions are pinned
to immutable revisions. The Wolfi runtime does not download packages during the
build; its CA bundle is copied from the pinned Rust builder.

The website route rejects bodies larger than `4KiB` before forwarding, and
Axum applies the same limit to telemetry. Fluxheim 1.8.3 also uses the
**server-wide** body ceiling for upstream responses. Keep it at `256KiB`,
with a `16MiB` aggregate request buffer budget. A server-wide `4KiB` limit
returns 502 for normal pages and larger images even when health checks pass.

## Image Caching

The app renders public images on demand. No database, S3 credentials, GPU or
image volume is required. The Fluxheim cache is off in this example. For Cloudflare,
use the [authenticated origin profile](../CLOUDFLARE.md#origin-and-visitor-addresses)
before setting up caching. The direct profile ignores incoming IP headers;
behind a CDN that makes visitors share the edge server's quota. Keep the entire
query string in the cache key and keep HTML and errors out of shared caches.
Use non-sensitive identifiers because image URLs may be cached or logged.

## Optional OpenTelemetry

OpenTelemetry metrics are disabled by default. Enable them only when you have an
OTLP collector or observability backend ready:

```bash
HASHAVATAR_OTLP=enabled \
HASHAVATAR_OTLP_ENDPOINT=https://otel.example.com/v1/metrics \
podman compose -f deploy/podman-compose.yml up -d --build
```

The app records aggregate request, page-view, visible-time, click, and avatar
generation metrics. Labels are bounded to routes, sections, click categories,
and avatar style choices; identities, tenant names, URLs, referrers, user
agents, and IP addresses are not sent as metric attributes by the application.
Images served by the CDN do not increment the origin render counter.

## Files

- `podman-compose.yml`: starts the app and Fluxheim gateway.
- `fluxheim.toml`: Fluxheim listener, TLS, redirect, and proxy config.
- `podman-compose.cloudflare.yml` and `fluxheim.cloudflare.toml`: optional
  authenticated Cloudflare origin configuration.
- `check-cloudflare-ips.py`: read-only IPv4 and IPv6 range comparison.
- `check-origin.sh`: checks full responses through the local HTTPS listener.
- `tls/`: create this locally for the certificate files. It is intentionally
  not committed.

## TLS Files

Place your certificate and key here:

```text
deploy/tls/hashavatar.app/fullchain.pem
deploy/tls/hashavatar.app/privkey.pem
```

The Fluxheim container runs as UID `65532`, so the mounted files must be
readable by that user:

```bash
sudo chown -R 65532:65532 deploy/tls
sudo chmod 0644 deploy/tls/hashavatar.app/fullchain.pem
sudo chmod 0600 deploy/tls/hashavatar.app/privkey.pem
```

Cloudflare Origin CA, Let's Encrypt, or another operator-managed certificate
can be used. This example does not request certificates automatically.

## Start

These commands are for **direct traffic**. Behind Cloudflare, follow the
[two-file startup procedure](../CLOUDFLARE.md#origin-and-visitor-addresses)
instead. Use the same Compose files for updates to retain client authentication.

From the repository root:

```bash
podman compose -f deploy/podman-compose.yml up -d --build
```

Or from this directory:

```bash
podman compose -f podman-compose.yml up -d --build
```

## Check

```bash
podman compose -f deploy/podman-compose.yml ps
podman logs hashavatar-fluxheim
podman logs hashavatar-app
deploy/check-origin.sh
```

Run [the check](check-origin.sh) from the repository root on the server.
It connects directly to Fluxheim on loopback with the `hashavatar.app` TLS
hostname. It verifies a legacy avatar URL redirects to the canonical WebP,
then checks for HTTP 200 and the right content type on the final 1024 px
image, health, homepage, OpenAPI and the social preview. For an origin-only
CA, set `CURL_CA_BUNDLE=/path/to/origin-ca.pem`. Pass the local HTTPS port as
an argument when it is not 443. This does not test the CDN.

In the Cloudflare profile, a check without a client certificate should fail.
For a local test, use a separate short-lived client certificate issued by the
dedicated origin-pull CA, stored outside the deployment directory:

```bash
ORIGIN_CLIENT_CERT=/secure/check.pem ORIGIN_CLIENT_KEY=/secure/check.key deploy/check-origin.sh
```

## Update

Before upgrading from 1.3, read the [migration guide](../VERSIONING.md).
Select the new website release, then repeat the [startup command](#start)
for your profile and run the [origin check](#check).
