# Caching Public Avatars With Cloudflare

The website renders a WebP on demand. A browser or CDN can reuse that image
without asking the renderer again. Eviction just causes a new render on the
next miss. For a permanent copy independent of the site or renderer version,
download the image and host it yourself.

## Upgrading From 1.3

The 2.0.0 renderer changes the artwork. Use `/v1/avatar.webp` and an explicit
`style_version=v2-alpha5` for the demo defaults. The old paths do not select
the old renderer. When reusing an existing URL, purge previous edge responses
and allow for browser caches. Route old traffic to a separate 1.3 origin if
the existing pixels must stay unchanged. See [Versioning](VERSIONING.md).

## Cache Rule

Use a proxied DNS record for the site and HTTPS to the origin. The 2.0 demo
generates `/v1/avatar.webp?...` URLs. Cloudflare includes WebP among its
[default cached extensions](https://developers.cloudflare.com/cache/concepts/default-cache-behavior/).
The older `/v1/avatar?...` and `/avatar/{kind}/{identity}/webp` paths have no
file extension. Merely returning `Content-Type: image/webp` and a long TTL does
not make them eligible.

To cover all three paths, create a **Cache Rule** for these requests (replace
the hostname for your own deployment):

```text
(http.host eq "hashavatar.app" and http.request.method in {"GET" "HEAD"} and
 (http.request.uri.path in {"/v1/avatar.webp" "/v1/avatar"} or
  (starts_with(http.request.uri.path, "/avatar/") and ends_with(http.request.uri.path, "/webp"))))
```

- **Cache eligibility:** Eligible for cache.
- **Cache key:** Keep the default [full query string](https://developers.cloudflare.com/cache/how-to/cache-keys/).
  Never ignore the query string: different IDs, namespaces, sizes, and styles
  share the same path. Copy the demo URL as-is to avoid duplicate cache entries.
- **Edge TTL and browser TTL:** Respect the origin headers. Do not force a TTL
  on every status code. The app allows one day in browsers and one year at
  the edge for successful avatars. Errors, including rate limits, use `no-store`.
- Do not cache the generator, translated HTML pages, telemetry, health checks
  or metrics. HTML includes a fresh CSP nonce. Never expose `/metrics` publicly.

The origin sends [CDN-specific cache headers](https://developers.cloudflare.com/cache/concepts/cdn-cache-control/).
Cloudflare consumes `Cloudflare-CDN-Cache-Control` and need not forward that
header to the browser. The Fluxheim example leaves its own cache disabled.

## Verify After Deployment

Use two GETs from the same location with **exactly the same URL**. Substitute
`/v1/avatar` to check the extensionless route on an existing 1.3 deployment.

```bash
url='https://hashavatar.app/v1/avatar.webp?id=demo-42&tenant=public&style_version=v2-alpha5&kind=cat&size=128'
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
