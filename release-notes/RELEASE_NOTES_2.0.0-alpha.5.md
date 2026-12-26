# hashavatar-website 2.0.0-alpha.5 Integration Notes

## Status

Development integration checkpoint. This source-only alpha is not tagged or
published as a production website release.

## Highlights

- Migrated the website from Hashavatar 1.3 preview APIs to the canonical 2.0
  prepared-request workflow.
- Switched raster and Open Graph rendering to the shared validated alpha.5
  scene implementation.
- Moved WebP generation, content metadata, and semantic cache keys to the new
  feature-gated formats boundary.
- Preserved the rendering parameters while mapping `color` to the
  new palette type and `accessory=none` to an empty bounded accessory stack.
- The demo now uses `/v1/avatar.webp` with the explicit `v2-alpha5` namespace
  for previews, downloads, and public links. Legacy image paths still work.
- Removed S3 and the AWS SDK. The site generates public WebP images on demand.
  The [Cloudflare guide](../CLOUDFLARE.md) covers cache keys and verification.
- Added byte-based ETags and conditional GET/HEAD responses. HTML and error
  responses opt out of caching.
- Kept custom IDs, namespaces and sizes when selecting an example. Improved
  clipboard feedback, mobile previews, keyboard navigation and language search.
  Offscreen galleries no longer request every thumbnail during editing.
- Retained the public WebP-only service policy while testing local Hashavatar
  alpha.5 commit `813aa0c`.

## Compatibility

Hashavatar 2.0 intentionally changes rendered pixels and Rust APIs. Users who
need the stable 1.3 behavior should use the `release/1.3` maintenance branch.

The signed-link route `/v1/avatar/link` and all `HASHAVATAR_S3_*` settings are
removed in 2.0. Requests with `persist=true` or `redirect=true` return 400.
Use public image URLs for embeds or download a copy for permanent hosting.
No existing objects are migrated or deleted by the app.
