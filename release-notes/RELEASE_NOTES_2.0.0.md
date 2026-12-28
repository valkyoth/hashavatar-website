# hashavatar-website 2.0.0 Release Notes

The 2.0 website uses [`hashavatar 2.0.0`](https://crates.io/crates/hashavatar/2.0.0)
from crates.io and serves public WebP images on demand. You can copy a URL
for an embed or download the exact image you want to keep. No account or
object store is required.

## What Changed

- The generator uses the canonical CPU renderer with SHA-512 identities,
  31 avatar families, 13 backgrounds, and family-aware style options.
  The website does not require the optional Vulkan or Metal backends
  from `hashavatar-gpu` or a native codec installation.
- WebP avatars and Open Graph previews now use the same validated rendering
  workflow. The existing style parameters still work: `color` selects a palette
  and `accessory=none` leaves the accessory stack empty.
- Changing an identity or style refreshes the preview and visible examples.
  Selecting a preset keeps your custom ID, namespace and output size.
  On mobile, gallery images load when you approach the gallery. The generator
  also improves clipboard feedback, keyboard navigation and language search.
- Rapid edits no longer request a full gallery for each change. If the
  request limit is reached, the last previews stay visible and a countdown
  shows when the generator will retry with your latest settings.
- Help and OpenAPI list the renderer's available choices. The reference
  documents the defaults, input limits and conditional image requests.
- New embeds use `/v1/avatar.webp`. Strong ETags identify the encoded WebP
  bytes, so clients can revalidate images with conditional GET or HEAD.
  Equivalent URLs redirect to one URL before rendering. HTML, redirects
  and errors use `Cache-Control: no-store`.
- Image requests count toward their quotas before validation. Large images
  and social previews share a weighted render budget with smaller previews.
- The Fluxheim example limits forwarded requests to 4 KiB without blocking
  larger HTML and image responses. A new [origin check](../deploy/README.md#check)
  tests the website through the local HTTPS proxy.
- An [optional Cloudflare profile](../CLOUDFLARE.md#origin-and-visitor-addresses)
  keeps visitor quotas separate behind the CDN. It requires a dedicated
  origin-pull CA and a second Compose file. Direct deployments need neither.
- The generator explains why IDs should be public. The privacy notice covers
  URL logging, CDN caching, optional aggregate metrics and AI-assisted
  translations. Language selection does not change rendering.

## Upgrading From 1.3

**Artwork changes.** Hashavatar 2.0 does not reproduce 1.3 pixels. Download
any images that must remain identical, or keep the
[1.3 maintenance branch](https://github.com/valkyoth/hashavatar-website/tree/release/1.3)
running separately. Old image routes redirect to the new renderer. Follow
HTTP `308` or copy the direct image URL from the generator.
Leave Style Version blank for the default artwork. The generator omits
`style_version` from new links unless you enter a custom namespace.
Earlier 2.0 preview links with an explicit default keep the same artwork.

**Signed storage links are removed.** The website no longer includes S3 or
the AWS SDK. `/v1/avatar/link` returns 404. Remove `persist` and `redirect`
from URLs and remove `HASHAVATAR_S3_*` settings. Unknown or repeated fields
and query parameters on path-style avatars now return 400.
No existing objects are migrated or deleted.

Use a public image URL such as
`/v1/avatar.webp?id=demo-42&tenant=public&kind=cat&size=256`.
Keep the complete query string in CDN cache keys. Review the
[migration guide](../VERSIONING.md) and [Cloudflare setup](../CLOUDFLARE.md)
before reusing old URLs.

## WebP and AVIF

The website uses lossless WebP for previews, public avatars and downloads.
In a local comparison during 2.0 development, WebP produced smaller files
than lossless AVIF in all 124 comparisons. Chrome decoded each pair to
identical pixels.

| Image | WebP bytes | AVIF bytes | WebP ms | AVIF ms |
| --- | ---: | ---: | ---: | ---: |
| 160 px, themed square | 1,975 | 9,770 | 0.33 | 4.14 |
| 256 px, themed square | 2,953 | 14,973 | 0.81 | 8.40 |
| 256 px, transparent circle | 2,328 | 17,608 | 0.66 | 7.80 |
| 1024 px, themed square | 10,442 | 54,098 | 12.25 | 68.12 |

These are averages across all 31 families using `{kind}@hashavatar.app`
in the default namespace. A separate Rust 1.101.0 release build enabled both
formats and timed three calls to `encode` per image and format after request
preparation. The timings exclude HTTP and caching and apply to these encoders
and samples, not to AVIF in general.
