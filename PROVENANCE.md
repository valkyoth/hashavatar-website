# Provenance

Website 2.0.0 uses the canonical Hashavatar 2.0 CPU renderer. The exact
renderer, core and formats packages are recorded in [Cargo.lock](Cargo.lock).
Local beta verification used `2.0.0-beta.1` at upstream commit `b9b257f`.
Published builds resolve the renderer through crates.io.

The website explicitly supplies `public` and `v2-alpha5` as the default
tenant and style namespace. The latter follows `hashavatar/render/v2-alpha5`,
not the Cargo version. See [Versioning](VERSIONING.md) for 1.3 migration.

## Asset statement

- No raster sprite sheets are bundled with the crate.
- No third-party character packs are bundled with the crate.
- No licensed avatar art is embedded in the crate as source assets.
- Avatar output is drawn procedurally from Rust code using geometric primitives.

## Generation model

- Identity input is hashed with `SHA-512`.
- Domain-separated SHA-512 traits are mapped into visual parameters such as
  proportions, colors, spacing, and facial details.
- A prepared request owns the validated fixed-point scene. The CPU
  rasterizer draws the image; automatic style fallback is selected explicitly.
- Only the WebP feature of `hashavatar` is enabled. GPU rendering, AVIF and
  the optional request-document schema are not used by the website.

## Current avatar families

- Cat, Dog, Robot, Fox, Alien, Monster, Ghost, Slime, Bird, Wizard, Skull,
  Paws, Planet, Rocket, Mushroom, Cactus, Frog, Panda, Cupcake, Pizza, Ice
  Cream, Octopus, Knight, Bear, Penguin, Dragon, Ninja, Astronaut, Diamond,
  Coffee Cup, and Shield.

## Background modes

- Themed
- White
- Black
- Dark
- Light
- Transparent
- Polka Dot
- Striped
- Checkerboard
- Grid
- Sunrise
- Ocean
- Starry

## Practical implication

The repository is materially different from avatar systems that depend on pre-made asset packs. The visuals are generated from code at runtime, which avoids the usual licensing concerns around bundled image libraries. This file is not legal advice; it is a technical provenance statement about how the repository is constructed.

## Output format

The public avatar API intentionally exposes WebP only. The generated Open Graph
preview endpoint uses PNG for its fixed social preview image.
