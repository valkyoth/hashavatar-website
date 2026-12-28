# Hetzner Deployment With Podman Compose And Fluxheim

This setup is intended for a single Hetzner server using Podman and Fluxheim.
The website checkout pins `hashavatar 2.0.0` from crates.io and builds without
a separate renderer checkout. For existing 1.3 sites, review
[the artwork and storage migration](VERSIONING.md) first.

## What You Get

- the `hashavatar.app` Rust service running on an internal container network
- Fluxheim running as the public HTTP/HTTPS gateway
- Wolfi-based runtime images for both Fluxheim and the Rust service
- long-cache avatar responses ready for Cloudflare

## Files

- [`deploy/podman-compose.yml`](./deploy/podman-compose.yml)
- [`deploy/fluxheim.toml`](./deploy/fluxheim.toml)
- [Optional Cloudflare overlay](./deploy/podman-compose.cloudflare.yml)
- [`Dockerfile`](./Dockerfile)

## Directory Layout

Recommended on the server:

```text
/srv/hashavatar-app/
  hashavatar-website/
    deploy/
      fluxheim.toml
      podman-compose.yml
      tls/
        hashavatar.app/
          fullchain.pem
          privkey.pem
    Dockerfile
    Cargo.toml
    Cargo.lock
    rust-toolchain.toml
    config/
    src/
```

## Prerequisites

- Podman
- podman-compose
- a DNS record for `hashavatar.app` pointing to your server
- a TLS certificate and private key mounted at `deploy/tls/hashavatar.app/fullchain.pem` and `deploy/tls/hashavatar.app/privkey.pem`
- optional: Cloudflare proxy with a dedicated zone-level origin-pull CA

Cloudflare Origin CA, Let's Encrypt, or another operator-managed certificate can
be used. Fluxheim validates and serves the mounted certificate; this deployment
example does not run a separate ACME client.

The Fluxheim container runs as UID `65532`, so the mounted certificate and key
must be readable by that container user. A common setup is:

```bash
sudo chown -R 65532:65532 deploy/tls
sudo chmod 0644 deploy/tls/hashavatar.app/fullchain.pem
sudo chmod 0600 deploy/tls/hashavatar.app/privkey.pem
```

## Start The Stack

For **Cloudflare**, follow the [authenticated origin procedure](./CLOUDFLARE.md#origin-and-visitor-addresses)
instead. Use both Compose files for startup and updates. The direct profile
does not trust Cloudflare headers, so using it behind Cloudflare groups
visitors by edge IP.

For **direct traffic**, from the root of the complete `hashavatar-website` checkout:

```bash
podman-compose -f deploy/podman-compose.yml up -d --build
```

## Update The Service

After choosing the new release, repeat the [startup procedure](#start-the-stack)
for the deployed profile.

Run [`deploy/check-origin.sh`](deploy/README.md#check) on the server before
sending traffic. Use the updated Fluxheim configuration with the `4KiB`
limit on the website route, not on all upstream responses.

## Notes

- Fluxheim listens publicly on `80` and `443`
- the Compose example pins the Fluxheim `1.8.3` Wolfi image by digest
- the Rust app stays internal on port `8080`
- both containers have CPU, memory, PID, and file-descriptor ceilings
- `HASHAVATAR_TRUSTED_PROXIES` is set to the private Compose network so the app
  only honors forwarded client IP headers from Fluxheim
- if Cloudflare is in front, keep DNS proxied and apply the cache rules from [`CLOUDFLARE.md`](./CLOUDFLARE.md)
- keep the complete query string in the cache key and respect the origin TTLs
- verify a repeated public WebP request returns `CF-Cache-Status: HIT`; no
  persistent image volume is needed
- do not expose the loopback-only `/metrics` endpoint via a public proxy
