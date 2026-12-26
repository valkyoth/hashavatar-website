# hashavatar-website 2.0.0-alpha.10 Integration Notes

This local checkpoint updates the website from alpha.8 to Hashavatar
`2.0.0-alpha.10` in `../hashavatar` at `791f358`. It is not a production release.

- The website still uses the canonical CPU renderer and lossless WebP.
  The optional Vulkan and Metal backends live in the separate
  `hashavatar-gpu` crate, which the website does not use.
- The artwork contract remains `hashavatar/render/v2-alpha5`. Existing avatar
  URLs and cache keys need no changes.
