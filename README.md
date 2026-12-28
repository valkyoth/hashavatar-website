# hashavatar.app

[hashavatar.app](https://hashavatar.app) is the interactive website for the
[`hashavatar` Rust crate](https://crates.io/crates/hashavatar). Choose a public
identifier, try different styles, then copy an image URL or download the WebP.
The site renders on demand without an account, database or image store.

**The ID is part of the public URL.** Prefer an opaque public ID over an email
address. Browsers and CDNs can cache the image, and infrastructure logs may
contain the complete URL.

## Website 2.0.0

The [2.0.0 release notes](release-notes/RELEASE_NOTES_2.0.0.md) cover the
changes from 1.3. The website is a private Cargo package (`publish = false`).
Only the reusable renderer is published to crates.io.

- **New artwork:** Hashavatar 2.0 uses a fixed-point CPU renderer and SHA-512.
  The same ID can look different from 1.3. Keep the
  [1.3 branch](https://github.com/valkyoth/hashavatar-website/tree/release/1.3)
  or a downloaded copy if you need the earlier artwork.
- **Public images:** Use `/v1/avatar.webp` for new embeds. The previous image
  routes redirect to that endpoint. `/v1/avatar/link`, signed redirects and S3 storage
  are gone. See [migration and URL stability](VERSIONING.md).
- **Generator:** Try 31 families, 13 backgrounds, a palette, an accessory,
  an expression and a shape. The gallery follows your settings. Language
  selection changes the site text, not the artwork.
- **Output:** The website uses lossless WebP. The renderer's optional GPU
  backends and AVIF encoder are not required. See the
  [format comparison](release-notes/RELEASE_NOTES_2.0.0.md#webp-and-avif).
- **Integrations:** `/help` has copyable examples. `/docs` covers limits and
  HTTP responses. `/docs/openapi.json` lists the accepted values and defaults.

## Quick Start

From the website checkout, use the [pinned Rust toolchain](rust-toolchain.toml).
Cargo downloads [`hashavatar 2.0.0`](https://crates.io/crates/hashavatar/2.0.0)
from crates.io using [Cargo.lock](Cargo.lock). No sibling repository is required.

```bash
cargo run --locked
```

Open [the generator](http://127.0.0.1:8080/) or
[the local reference](http://127.0.0.1:8080/docs). The default bind is
`127.0.0.1:8080`. Set `PORT=3011` to change the port. Only the container
example binds to `0.0.0.0` by default, on a private network.

## Trust Dashboard

| Area | Status |
| --- | --- |
| Website license | `EUPL-1.2` |
| Renderer | `hashavatar 2.0.0` from crates.io, canonical CPU rendering, WebP only |
| Pinned Rust toolchain | Rust `1.101.0` |
| MSRV | Rust `1.101` |
| Runtime container | Wolfi |
| Gateway example | Fluxheim `1.8.3` Wolfi image, digest-pinned |
| HTTP framework | `axum` |
| Image delivery | On demand, with browser and CDN caching |
| Rate limiter | Bounded LRU map |
| Forwarded IP policy | Trusted proxies only |
| Internal errors | Detailed logs, generic client body |
| Security headers | CSP, permissions policy, referrer policy, `nosniff`, frame denial, CORP, COOP, HSTS |
| Release evidence | fmt, metadata, docs, clippy, tests, deny, audit, smoke, SBOM, reproducibility |
| Release inputs | Actions and container images pinned to immutable revisions |
| Code scanning | GitHub CodeQL default setup |

Security-control details live in
[docs/SECURITY_CONTROLS.md](docs/SECURITY_CONTROLS.md). Rendering provenance
lives in [PROVENANCE.md](PROVENANCE.md). URL stability expectations live in
[VERSIONING.md](VERSIONING.md).

## Public API

### Query Avatar

```text
GET /v1/avatar.webp?id=demo-42&tenant=public&algorithm=sha512&kind=cat&background=themed&accessory=none&color=default&expression=default&shape=square&format=webp&size=256
```

For an HTML embed, use the complete URL and escape the query separators:

```html
<img src="https://hashavatar.app/v1/avatar.webp?id=demo-42&amp;tenant=public&amp;algorithm=sha512&amp;kind=cat&amp;background=themed&amp;accessory=none&amp;color=default&amp;expression=default&amp;shape=square&amp;format=webp&amp;size=128"
     alt="Profile avatar" width="128" height="128">
```

The generator copies a canonical image URL. Shorthand links, equivalent
spellings and the previous `/v1/avatar` route return a single `308` before
rendering. Follow the `Location` header (for example, `curl -L`) or use the
copied URL directly. Keep the entire query string in the CDN cache key.
When using a custom `style_version`, append it after `size`.

Supported query parameters (use each at most once). Unknown or repeated fields
return `400`. Do not add tracking parameters or cache busters to image URLs.

| Parameter | Default | Notes |
| --- | --- | --- |
| `id` | `cat@hashavatar.app` | Public ID. An omitted ID uses the demo value. An explicitly empty ID is invalid. |
| `tenant` | `public` | Namespace tenant for isolation. |
| `style_version` | Omitted | Leave blank for the [default artwork](VERSIONING.md#stable-rendering-contract). A custom namespace such as `brand-1` changes the image. |
| `algorithm` | `sha512` | Identity hash algorithm. Only `sha512` is supported. |
| `kind` | `cat` | One of the 31 families listed below. |
| `background` | `themed` | Background mode: `themed`, `white`, `black`, `dark`, `light`, `transparent`, `polka-dot`, `striped`, `checkerboard`, `grid`, `sunrise`, `ocean`, or `starry`. |
| `accessory` | `none` | Optional style layer: `none`, `glasses`, `hat`, `headphones`, `crown`, `bowtie`, `eyepatch`, `scarf`, `halo`, or `horns`. |
| `color` | `default` | Accent color: `default`, `neon-mint`, `pastel-pink`, `crimson`, `gold`, or `deep-sea-blue`. |
| `expression` | `default` | Facial expression: `default`, `happy`, `grumpy`, `surprised`, `sleepy`, `winking`, `cool`, or `crying`. |
| `shape` | `square` | Avatar crop shape: `square`, `circle`, `squircle`, `hexagon`, or `octagon`. |
| `format` | `webp` | Output format. Only `webp` is supported for avatar responses. |
| `size` | `256` | Square image size in pixels, from `64` to `1024`. |

Families: `cat`, `dog`, `robot`, `fox`, `alien`, `monster`, `ghost`, `slime`,
`bird`, `wizard`, `skull`, `paws`, `planet`, `rocket`, `mushroom`, `cactus`,
`frog`, `panda`, `cupcake`, `pizza`, `icecream`, `octopus`, `knight`, `bear`,
`penguin`, `dragon`, `ninja`, `astronaut`, `diamond`, `coffee-cup`, `shield`.

Prefer a random public ID. If you derive an ID from an existing value, hash it
before constructing the URL. A predictable input can still be guessed:

```bash
printf '%s' 'user@example.com' | sha256sum | cut -d' ' -f1
```

### Path Avatar

```text
GET /avatar/cat/demo-42/webp
GET /avatar/fox/demo-42/webp
```

Path requests redirect to the WebP URL with the default tenant, style version, themed background, default
style layers, and `256` pixel size. They do not accept query parameters.
Use the query route for custom settings.
All image routes accept `GET` and `HEAD`.

### HTTP Responses

| Status | Meaning |
| --- | --- |
| `200` | WebP image, or headers only for `HEAD`. |
| `304` | The supplied `If-None-Match` matches the current ETag. |
| `308` | Equivalent URL. Follow the same-origin `Location` to the canonical image. |
| `400` | Invalid identity, namespace or options. |
| `408` | Generation timed out. |
| `429` | Client quota reached. Wait the number of seconds in `Retry-After` before retrying. |
| `500` | Internal error. |
| `503` | Not enough render capacity. Wait for `Retry-After` before retrying. |

## Limits

| Limit | Value |
| --- | --- |
| Minimum avatar size | `64` pixels |
| Maximum avatar size | `1024` pixels |
| Maximum service identity input | `512` bytes |
| Maximum namespace tenant | `64` ASCII path-safe bytes |
| Maximum namespace style version | `64` ASCII path-safe bytes |
| Maximum request body | `4KiB` |
| Rate-limit buckets | `65,536` |
| Avatar render timeout | `3s` |
| Open Graph render timeout | `9s` |
| Render budget per process, shared with Open Graph | `16` units |
| Avatar requests per origin client per minute, across all WebP routes | `240` |
| Open Graph requests per origin client per minute | `60` |

Each matched image request counts once, before parsing or validation.
If both a redirect and its destination reach the origin, they count separately.
Avatars up to 256 px use one unit, 257-512 px use two, and larger avatars
and Open Graph images use four each. A render holds its units until it finishes,
even if the client disconnects or times out.

The generator prioritizes the main preview and waits for edits to settle before
loading the visible presets. If a preview or preset receives `429`, a countdown
shows how long to wait. The last successful images stay visible. You can still
edit the settings and copy the new URL. Download and Open Raw resume with the
latest settings when the countdown ends.

The service accepts email-shaped identifiers for compatibility, but stable
internal ids or one-way hashes are preferred when you want less personal data
in URL logs. It validates its own public size, identity, and namespace ranges
before calling the renderer. Namespace components may contain only ASCII
letters, digits, hyphens, and underscores.

The website requests automatic style fallback. Accessory and expression layers
apply to character-style avatar families.
Object-style families such as `planet`, `rocket`, `paws`, `mushroom`,
`cactus`, `cupcake`, `pizza`, `icecream`, `diamond`, `coffee-cup`, and
`shield` are normalized to `accessory=none` and `expression=default`.

## Determinism And Caching

Avatar responses are deterministic for the tuple:

```text
tenant + style_version + sha512 + id + kind + background + accessory + color + expression + shape + webp + size
```

This makes aggressive edge caching appropriate. Avatar responses include:

- `Cache-Control: public, max-age=86400, s-maxage=31536000, immutable`
- `CDN-Cache-Control: public, max-age=31536000, immutable`
- `Cloudflare-CDN-Cache-Control: public, max-age=31536000, immutable`
- A strong `ETag` based on the WebP bytes. A matching `If-None-Match` on
  GET or HEAD returns `304 Not Modified` with no body.

The one-day browser and one-year shared cache lifetimes are freshness limits,
not retention guarantees. A miss can always be rendered again. Redirects, errors and
nonce-bearing HTML use `Cache-Control: no-store`. See [Cloudflare setup](CLOUDFLARE.md)
for eligibility, the full query key, and how to verify edge hits.

The recommended production strategy is:

- use a stable internal user id or one-way hash as `id`
- use `tenant` for product or environment isolation
- use `style_version` for visual rollouts
- change `style_version` intentionally when cached visuals should change

## Configuration

General:

- `PORT`: defaults to `8080`.
- `PUBLIC_WEBSITE_HOST`: bind address, defaults to `127.0.0.1`.
- `HASHAVATAR_TRUSTED_PROXIES`: empty by default.

Privacy-preserving OpenTelemetry metrics:

- `HASHAVATAR_OTLP` set to `enabled` to export OTLP metrics; defaults to
  disabled
- `HASHAVATAR_OTLP_ENDPOINT` for the OTLP metrics endpoint, for example
  `https://otel.example.com/v1/metrics`; plaintext HTTP is accepted only for a
  loopback-local collector

`HASHAVATAR_TRUSTED_PROXIES` accepts a comma or whitespace separated list of IP
addresses and CIDR ranges. Forwarded client IP headers are ignored unless the
direct peer address matches this allowlist. Keep this allowlist limited to
proxies that overwrite or correctly append client IP headers; rate-limit state
is intentionally sized for the real client IP space of the deployment. IPv6
clients are grouped by `/64` for rate limiting so rotating interface addresses
does not create a fresh quota.

The [Cloudflare deployment profile](CLOUDFLARE.md#origin-and-visitor-addresses)
requires zone-specific client authentication at Fluxheim. Use it behind
Cloudflare so visitors do not share an edge server's quota. The base deployment
is for direct traffic and ignores inbound client IP headers at Fluxheim.

Do not proxy `/metrics` from a public listener. The endpoint is intended for
local scraping only; a same-host reverse proxy can make the loopback peer check
pass if it forwards the route.

When OpenTelemetry is enabled, the application exports aggregate counters and
histograms for requests, page views, visible page time, outbound clicks, demo
actions, and avatar generations by bounded style choices. It does not attach
raw identities, tenant names, URLs, referrers, user agents, cookies, or IP
addresses as metric attributes. Origin render counts exclude CDN hits. UI
generation events count completed preview changes, not initial page loads or
gallery thumbnails.

## Website Languages

The website includes 112 locales. English (EU) uses `/`, `/help`, `/docs`,
`/privacy` and `/terms`. Other languages use a prefix, for example `/fr/help`.

Translations are AI-assisted best-effort text. We welcome native speakers to
double-check their language, improve phrasing, and open a pull request or commit
against the TOML keys in [config/i18n/keys](config/i18n/keys). The language
layer only changes website copy; it never changes generated avatar identity,
namespace, style, or API parameters.

<details>
<summary>Language prefixes</summary>

- `/en-gb/` for English (UK)
- `/en-us/` for English (US)
- `/fr/` for French
- `/de/` for German
- `/sv/` for Swedish
- `/no/` for Norwegian
- `/nl/` for Dutch
- `/fi/` for Finnish
- `/is/` for Icelandic
- `/es/` for Spanish
- `/pt/` for Portuguese
- `/it/` for Italian
- `/ja/` for Japanese
- `/zh/` for Chinese (Simplified)
- `/zh-tw/` for Chinese (Traditional)
- `/vi/` for Vietnamese
- `/th/` for Thai
- `/hi/` for Hindi
- `/bn/` for Bengali
- `/ta/` for Tamil
- `/eo/` for Esperanto
- `/da/` for Danish
- `/la/` for Latin
- `/gsw/` for Swiss German
- `/ko/` for Korean
- `/ru/` for Russian
- `/uk/` for Ukrainian
- `/vlaams/` for Flemish
- `/fr-be/` for Belgian French
- `/fr-ca/` for Canadian French
- `/en-ca/` for Canadian English
- `/tr/` for Turkish
- `/lt/` for Lithuanian
- `/lv/` for Latvian
- `/pl/` for Polish
- `/el/` for Greek
- `/hu/` for Hungarian
- `/et/` for Estonian
- `/ovd/` for Elfdalian
- `/bg/` for Bulgarian
- `/cs/` for Czech
- `/hr/` for Croatian
- `/be/` for Belarusian
- `/ga/` for Irish
- `/lb/` for Luxembourgish
- `/ro/` for Romanian
- `/sr/` for Serbian
- `/nap/` for Neapolitan
- `/sk/` for Slovak
- `/sl/` for Slovene
- `/fy/` for West Frisian
- `/se/` for Northern Sami
- `/scn/` for Sicilian
- `/ar/` for Modern Standard Arabic
- `/ar-ae/` for Emirati Arabic
- `/ar-eg/` for Egyptian Arabic
- `/ar-sa/` for Saudi Arabic
- `/id/` for Indonesian
- `/ur/` for Urdu
- `/mr/` for Marathi
- `/jv/` for Javanese
- `/pt-br/` for Brazilian Portuguese
- `/es-mx/` for Mexican Spanish
- `/ms/` for Malay
- `/fil/` for Filipino
- `/fa/` for Persian
- `/he/` for Hebrew
- `/sw/` for Swahili
- `/pa/` for Punjabi
- `/te/` for Telugu
- `/gu/` for Gujarati
- `/kn/` for Kannada
- `/ml/` for Malayalam
- `/ne/` for Nepali
- `/si/` for Sinhala
- `/my/` for Burmese
- `/km/` for Khmer
- `/lo/` for Lao
- `/mn/` for Mongolian
- `/ha/` for Hausa
- `/yo/` for Yoruba
- `/ig/` for Igbo
- `/am/` for Amharic
- `/om/` for Oromo
- `/so/` for Somali
- `/zu/` for Zulu
- `/af/` for Afrikaans
- `/ca/` for Catalan
- `/eu/` for Basque
- `/gl/` for Galician
- `/cy/` for Welsh
- `/sq/` for Albanian
- `/bs/` for Bosnian
- `/mk/` for Macedonian
- `/mt/` for Maltese
- `/hy/` for Armenian
- `/ka/` for Georgian
- `/az/` for Azerbaijani
- `/kk/` for Kazakh
- `/uz/` for Uzbek
- `/ky/` for Kyrgyz
- `/tg/` for Tajik
- `/tk/` for Turkmen
- `/ps/` for Pashto
- `/ckb/` for Kurdish Sorani
- `/ku/` for Kurdish Kurmanji
- `/ti/` for Tigrinya
- `/rw/` for Kinyarwanda
- `/mg/` for Malagasy
- `/sn/` for Shona
- `/xh/` for Xhosa

</details>

Locale configuration lives in [config/locales.toml](config/locales.toml), and
translated website keys live in [config/i18n/keys](config/i18n/keys). The
searchable language menu uses normal links and does not set cookies. Locale selection only
changes website text, navigation, and telemetry locale labels; avatar API URLs,
identity values, and rendering parameters stay unchanged.

The Elfdalian (`/ovd/`) locale is a best-effort translation and should be
reviewed by a native speaker before being treated as authoritative.
The West Frisian (`/fy/`) and Northern Sami (`/se/`) locales are also
best-effort translations and should be reviewed by native speakers.
Right-to-left languages use a mirrored layout. API examples, generated URLs, and code
snippets remain left-to-right so copied endpoint text stays readable.

## Testing And Release Evidence

Run the fast local gate:

```bash
scripts/checks.sh
```

Run the runtime smoke test:

```bash
scripts/smoke_local.sh
```

Optional browser regression test (Node.js 22+, Chrome and `playwright-core`).
It runs temporary loopback services and a local collector. No external account
or browser extension is needed. With `playwright-core` already available to
Node, run:

```bash
cargo build --locked
node --test scripts/smoke_browser.cjs
```

This checks the gallery and preview, quota countdown and recovery, download
contents, clipboard feedback, cross-origin image embeds, telemetry fields,
and the mobile language menu. A separate service verifies browser cache reuse
so gallery requests cannot affect the exact render counts.

Run the complete local gate, including SBOMs and reproducibility:

```bash
scripts/stable_release_gate.sh check
```

The [release checklist](CONTRIBUTING.md#releasing-the-website) covers registry
verification and the stricter `release` gate. The repository includes:

- release metadata validation
- Markdown link checks
- security invariant checks
- clippy with warnings denied
- unit tests for rate limiting, trusted proxy handling, body limits, transport
  validation, renderer validation, cache keys, and internal error disclosure
- local HTTP smoke tests for health, WebP rendering, security headers,
  cache revalidation, unsupported algorithm/format/style rejection, oversized
  body rejection, and invalid namespace rejection
- local Podman smoke tests for the Wolfi image when
  `HASHAVATAR_WEBSITE_GATE_PODMAN=1` is set
- `cargo deny` dependency and license policy
- RustSec advisory scanning
- SPDX and CycloneDX SBOM generation
- reproducible release build checks
- GitHub CodeQL default setup

## Deployment

For self-hosting with Podman and Fluxheim, see:

- [DEPLOYMENT-HETZNER.md](DEPLOYMENT-HETZNER.md)
- [deploy/README.md](deploy/README.md)
- [deploy/podman-compose.yml](deploy/podman-compose.yml)
- [deploy/fluxheim.toml](deploy/fluxheim.toml)

Compose builds the website with the Wolfi runtime image and places Fluxheim
in front of it as the public TLS reverse proxy. See [Cloudflare setup](CLOUDFLARE.md) for
cache eligibility and verification. Run the [origin check](deploy/README.md#check)
on the server before routing traffic to the new deployment.

A `v2.0.0` release tag publishes these Wolfi image names to GitHub Container Registry:

```text
ghcr.io/valkyoth/hashavatar-website:v2.0.0
ghcr.io/valkyoth/hashavatar-website:v2.0.0-wolfi
```

Manual workflow runs from the default branch also publish `dev`, `dev-wolfi`,
`latest`, and `latest-wolfi` tags.

## Related Projects

- [`hashavatar`](https://crates.io/crates/hashavatar)
- [`hashavatar 2.0.0` docs](https://docs.rs/hashavatar/2.0.0/hashavatar/)
- [`hashavatar` source](https://github.com/valkyoth/hashavatar)

## License

Licensed under the European Union Public Licence v. 1.2
([LICENSE](LICENSE), [LICENSE-EUPL-1.2.txt](LICENSE-EUPL-1.2.txt)).
