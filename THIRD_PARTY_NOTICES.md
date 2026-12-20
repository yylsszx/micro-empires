# Third-party notices

This project redistributes and adapts third-party open-source material.
The copyrights of that material remain with their authors.

## The Human Box (art)

A large part of the pixel art used by MicroEmpires — people figures,
buildings (castle, town walls, gates, towers, homes, temples, windmills, barns,
markets, wells), animals (deer, wolf, sheep, cow, horse, chicken and others)
and the 46-colour master palette — is derived from **The Human Box** by
Mohamad Homsi, licensed MIT:

- Upstream: https://github.com/1homsi/thehumanbox
- Upstream license: https://github.com/1homsi/thehumanbox/blob/main/LICENSE
  (MIT, Copyright (c) 2026 Mohamad Homsi)
- What we take: `apps/web/src/game/render/pixel-art/**` (figures, outfits,
  buildings, palette), `pixel-fauna.ts`, `fauna-layout.ts`, plus parts of
  `docs/ART_DIRECTION.md` which we follow as our style guide.
- How: `scripts/thb-port/` rasterises those TypeScript pixel grids with Node
  into `web/art/sprites.json`, a data table the game loads at runtime.
  Original MIT license text is reproduced above and in
  `THIRD_PARTY_LICENSES/thehumanbox.LICENSE`.

Sprites that The Human Box does not provide (soldiers, siege engines,
projectiles, banners, breach rubble, weather and combat effects) were drawn
for this project following The Human Box's art direction: one pixel size,
light from the top-left, one master palette, flat tones with a single ink
outline. They are licensed MIT as part of this repository.

## The Human Box palette

The 46-colour master palette is adapted from the **Apollo palette** by
AdamCYounis (public domain dedication; see
https://github.com/AdamCYounis/Apollo-palette), as adapted by The Human Box.
