# hashavatar-website 2.0.0-alpha.7 Integration Notes

This local checkpoint uses the Hashavatar `2.0.0-alpha.7` checkout at
`cbf05a6`. It is not a production release.

- Kept the `v2-alpha5` style namespace and existing public image URLs.
  The renderer's artwork contract has not changed since `46be99e`.
- Kept the WebP-only rendering API. The new optional rendering-request
  schema is not needed for the website's existing URL parameters.

The [alpha.5 integration notes](RELEASE_NOTES_2.0.0-alpha.5.md) cover the
website changes from 1.3, including the removal of signed storage links.
