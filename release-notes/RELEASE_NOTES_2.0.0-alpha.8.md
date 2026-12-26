# hashavatar-website 2.0.0-alpha.8 Integration Notes

This local checkpoint uses Hashavatar `2.0.0-alpha.8` from `../hashavatar`
at `d7d665c`. It keeps the `v2-alpha5` artwork namespace and existing image
URLs. It is not a production release.

## WebP and AVIF

The renderer now offers optional lossless AVIF. The website keeps WebP for
previews, public URLs and downloads. AVIF produced larger files in all 124
comparisons, with identical pixels when decoded in Chrome.

| Image | WebP bytes | AVIF bytes | WebP ms | AVIF ms |
| --- | ---: | ---: | ---: | ---: |
| 160 px, themed square | 1,975 | 9,770 | 0.33 | 4.14 |
| 256 px, themed square | 2,953 | 14,973 | 0.81 | 8.40 |
| 256 px, transparent circle | 2,328 | 17,608 | 0.66 | 7.80 |
| 1024 px, themed square | 10,442 | 54,098 | 12.25 | 68.12 |

These are local averages across all 31 families using `{kind}@hashavatar.app`
in the default namespace. A separate Rust 1.101.0 release build enabled both
formats and timed three calls to `encode` per image and format after request
preparation. The timings exclude HTTP and caching and apply to these encoders
and samples, not to AVIF in general.
