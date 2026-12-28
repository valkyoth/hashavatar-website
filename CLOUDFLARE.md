# Caching Public Avatars With Cloudflare

The website renders a WebP on demand. A browser or CDN can reuse that image
without asking the renderer again. Eviction just causes a new render on the
next miss. For a permanent copy independent of the site or renderer version,
download the image and host it yourself.

## Upgrading From 1.3

The 2.0.0 renderer changes the artwork. Use `/v1/avatar.webp` and omit
`style_version` for the demo defaults. The old paths do not select
the old renderer. When reusing an existing URL, purge previous edge responses
and allow for browser caches. Route old traffic to a separate 1.3 origin if
the existing pixels must stay unchanged. See [Versioning](VERSIONING.md).

## Origin and Visitor Addresses

The base Compose file is for a **direct** Fluxheim origin. Behind Cloudflare
it would group visitors by edge IP. For proxied DNS over HTTPS, use the
[Cloudflare overlay](deploy/podman-compose.cloudflare.yml) below. This is
not a Cloudflare Tunnel configuration.

1. Configure HTTPS to the origin in **Full (strict)** mode. Keep the existing
   origin server certificate and key. Configure
   [zone-level Authenticated Origin Pulls](https://developers.cloudflare.com/ssl/origin-configuration/authenticated-origin-pull/set-up/zone-level/)
   with a client certificate issued by a CA dedicated to your zone. The
   [shared global certificate and IP ranges alone](https://developers.cloudflare.com/fundamentals/reference/http-headers/#trust-visitor-ip-headers)
   do not identify your zone. Enable the client certificate for **both**
   the apex and `www` before requiring it at the origin.
2. Put only that client CA's **public PEM** in
   `deploy/tls/hashavatar.app/origin-pull-ca.pem`, readable by Fluxheim
   (container UID 65532). This is separate from the origin's server CA.
   Never mount the CA private key or Cloudflare's client key in the containers.
3. Keep the visitor IP headers enabled. Do not select Pseudo IPv4's
   **Overwrite Headers** mode. Verify the TCP source reaching Fluxheim is
   the Cloudflare edge, not a local NAT gateway. If a port forward rewrites
   the source, fix source preservation instead of trusting that gateway.
   Restrict public origin access to the [published Cloudflare ranges](https://www.cloudflare.com/ips/).
4. From the repository root, compare the pinned ranges with Cloudflare's
   [IP API](https://developers.cloudflare.com/api/ips/methods/list/) (Python 3.11+)
   and use **both** files for startup and every update:

   ```bash
   python3 deploy/check-cloudflare-ips.py
   podman compose -f deploy/podman-compose.yml -f deploy/podman-compose.cloudflare.yml up -d --build
   ```

The [overlay configuration](deploy/fluxheim.cloudflare.toml) requires client
authentication for all HTTPS connections. Fluxheim resolves the rightmost
untrusted address in `X-Forwarded-For` from trusted edge peers, replaces
`X-Forwarded-For` and `X-Real-IP` with that single address and removes alternate
IP headers. Keep `HASHAVATAR_TRUSTED_PROXIES` restricted to the private
Fluxheim network. Do not add Cloudflare ranges to the app.

Run the [local origin check](deploy/README.md#check) with an authorized
test certificate before directing traffic to the new origin. Without a
certificate, the HTTPS handshake must fail. Recheck ranges periodically and
before deploying. The checker never edits trust: review changes, update
the overlay and firewall together, then recreate Fluxheim and verify again.

## Cache Rule

Use a proxied DNS record for the site and HTTPS to the origin. The 2.0 demo
generates `/v1/avatar.webp?...` URLs. Cloudflare includes WebP among its
[default cached extensions](https://developers.cloudflare.com/cache/concepts/default-cache-behavior/).
The older `/v1/avatar?...` and `/avatar/{kind}/{identity}/webp` paths, and
valid noncanonical queries, return a same-origin `308` without rendering.
The redirect is not cacheable. Its destination is the single cacheable
WebP for those options. An alias can still reach the origin for validation.

To cover the final images, create a **Cache Rule** for these requests (replace
the hostname for your own deployment):

```text
(http.host eq "hashavatar.app" and http.request.method in {"GET" "HEAD"} and
 http.request.uri.path eq "/v1/avatar.webp")
```

- **Cache eligibility:** Eligible for cache.
- **Cache key:** Keep the default [full query string](https://developers.cloudflare.com/cache/how-to/cache-keys/).
  Never ignore the query string: different IDs, namespaces, sizes, and styles
  share the same path. Copy the demo URL as-is to avoid duplicate cache entries.
  Unknown or duplicate keys return `400`; the path-style route accepts no query.
  Preserve parameter order and encoding when forwarding to the origin.
  Rewriting the canonical query on its way to the service can cause a redirect loop.
- **Edge TTL and browser TTL:** Respect the origin headers. Do not force a TTL
  on every status code. The app allows one day in browsers and one year at
  the edge for successful avatars. Redirects and errors, including rate limits, use `no-store`.
- Do not cache the generator, translated HTML pages, telemetry, health checks
  or metrics. HTML includes a fresh CSP nonce. Never expose `/metrics` publicly.

The origin sends [CDN-specific cache headers](https://developers.cloudflare.com/cache/concepts/cdn-cache-control/).
Cloudflare consumes `Cloudflare-CDN-Cache-Control` and need not forward that
header to the browser. The Fluxheim example leaves its own cache disabled.

## Verify After Deployment

Use two GETs from the same location with **exactly the same canonical URL**.
If you see a `308`, use the URL from `Location` for both checks.

```bash
url='https://hashavatar.app/v1/avatar.webp?id=demo-42&tenant=public&algorithm=sha512&kind=cat&background=themed&accessory=none&color=default&expression=default&shape=square&format=webp&size=128'
for attempt in 1 2; do
  curl -fsS -D - -o /dev/null "$url" |
    grep -Ei '^(HTTP/|content-type:|cache-control:|etag:|cf-cache-status:|age:)'
done
```

Expect a WebP response and look for `CF-Cache-Status: HIT`. A cold request
may return `MISS` first. `DYNAMIC` means the request was not eligible: check
rule order, the hostname, Development Mode and cache bypass rules. For
`BYPASS`, check the origin headers and any response rules. See
[Cloudflare cache responses](https://developers.cloudflare.com/cache/concepts/cache-responses/).

Repeat with `size=256`. Its ETag and dimensions should differ from the
128-pixel image. If they do not, check the query-string policy before using
the rule for real visitors. A local `304` confirms revalidation, not an edge hit.

## Operating Notes

- Use opaque public IDs. URLs, including the identifier, can be cached or logged.
- Change `style_version` for a new visual rollout. Changing it changes both the
  cache key and renderer namespace. Purge old entries if deploying different
  pixels at the same URLs. Avoid long shared caching of experimental builds.
- Origin counters measure requests that reach the app, not all image views.
  Use edge analytics for cache hits and apply appropriate edge rate limits.
  Restrict origin access and trust only your configured reverse proxies.
