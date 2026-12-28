# Versioning Policy

`hashavatar-website` is the deployable demo application for `hashavatar`. Its
Cargo package is private (`publish = false`); version tags describe website and
container releases, not crates.io releases. The version in
`/docs/openapi.json` is the website version. A local trial may use a
pre-release renderer while preparing the next website release.

## Migrating From 1.3 to 2.0.0

1. Keep a copy of any image that must not change. The new renderer has
   different pixels. For a gradual rollout keep the
   [1.3 maintenance branch](https://github.com/valkyoth/hashavatar-website/tree/release/1.3)
   available on a separate origin.
2. Replace signed storage links with public WebP URLs or self-host the
   downloaded files. The website has no private image mode. The former
   `/v1/avatar/link` route is gone. Remove `persist` and `redirect`, even when
   set to false, and remove the old `HASHAVATAR_S3_*` environment
   variables. Existing stored objects remain under your control.
3. Generate new links with `/v1/avatar.webp`. Include the ID, tenant and
   any custom options. Check representative images before switching traffic.
   Unknown and repeated parameters return 400. Path-style URLs take no query.
   The older `/v1/avatar` and path-style routes redirect to **2.0** artwork.
   Follow the `308` response or use the generator's full URL for a direct image.
   The `v1` URL prefix identifies the HTTP interface, not the renderer.
4. Preserve the full query string and its order at the edge. For URLs shared with 1.3,
   purge stale CDN entries or use new URLs. Browser caches may still hold
   previous responses. See [Cloudflare setup](CLOUDFLARE.md).

## Stable Rendering Contract

Within a major release line, the project aims to keep avatar output stable for the same:

- `tenant`
- `style_version`
- `algorithm`
- `id`
- `kind`
- `background`
- `accessory`
- `color`
- `expression`
- `shape`
- `format`
- `size`

That means an application can cache and embed avatar URLs without expecting silent visual churn during normal minor and patch upgrades.

The generator omits `style_version` when the field is blank. The server
still uses `v2-alpha5` internally, so earlier URLs with that explicit value
produce the same images. This namespace is an identity input, not a package
version. To reproduce the website defaults in Rust, pass `public` and
`v2-alpha5` as the tenant and style version. Values such as `v2` and
`default` are custom namespaces, not aliases.

Visual stability is not a guarantee of byte-identical encoding across codec
updates. The ETag always identifies the actual WebP bytes returned.

## When Output May Change

Visual output may change when:

- you intentionally change `style_version`
- you intentionally change `tenant`
- the service adopts a renderer release with documented visual changes
- a narrowly scoped rendering bug fix is required and documented

## Recommended Production Strategy

- treat `tenant` as your product or environment namespace
- omit `style_version` for the demo look, or choose your own
  namespace for an intentional visual rollout
- keep `algorithm=sha512` and `format=webp`; the public API rejects other modes
- email-shaped identifiers are accepted, but stable internal ids or one-way
  hashes are preferred when you want less personal data in URL logs

## Regression Protection

The repository tests renderer output, request normalization, equivalent image
routes, documentation defaults and HTTP revalidation. Follow the
[release checklist](CONTRIBUTING.md#releasing-the-website) before publishing
an image or tagging a website release.
