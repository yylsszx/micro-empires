// Port The Human Box's pixel grids (MIT) into MicroEmpires' sprite table.
//
//   node scripts/thb-port/port.mjs
//
// Writes web/art/sprites.json and web/art/art-preview.txt (ASCII art for
// review). Upstream source lives in third_party/thehumanbox; see
// THIRD_PARTY_NOTICES.md. Everything we draw ourselves follows THB's art
// direction: one pixel size, light from the top-left, flat tones from the
// Apollo palette, one ink outline.

import { mkdirSync, writeFileSync, statSync } from 'node:fs'
import { dirname, join } from 'node:path'
import { fileURLToPath } from 'node:url'

const ROOT = join(dirname(fileURLToPath(import.meta.url)), '..', '..')
const THB = ROOT + '/third_party/thehumanbox/src/game/'
const OUT = ROOT + '/web/art'

// ---- upstream imports -------------------------------------------------------
const { PALETTE_HEX, PALETTE_RGB, C, INK, ROOF } = await import(THB + 'render/pixel-art/palette.ts')
const { Art, rows } = await import(THB + 'render/pixel-art/art.ts')
const towers = await import(THB + 'render/pixel-art/buildings/towers.ts')
const homes = await import(THB + 'render/pixel-art/buildings/homes.ts')
const faith = await import(THB + 'render/pixel-art/buildings/faith.ts')
const farm = await import(THB + 'render/pixel-art/buildings/farm.ts')
const props = await import(THB + 'render/pixel-art/buildings/props.ts')
const { figureCell } = await import(THB + 'render/pixel-art/people/figure.ts')
const { drawPixelFauna } = await import(THB + 'render/pixel-fauna.ts')
const { paintFaunaGrid } = await import(THB + 'render/fauna-layout.ts')

// ---- palette bookkeeping ----------------------------------------------------
const palList = ['#000000', ...PALETTE_HEX.map((h) => '#' + h)]
const palIndex = new Map(palList.map((hex, i) => [hex, i]))
const idxOf = (hex) => {
  let i = palIndex.get(hex)
  if (i === undefined) {
    i = palList.length
    palList.push(hex)
    palIndex.set(hex, i)
  }
  return i
}

// ---- frame table ------------------------------------------------------------
const frames = []
function addFrame(name, w, h, ax, ay, px) {
  frames.push({ name, w, h, ax, ay, px })
}
function fromArt(name, a, anchor = 'bottom') {
  // a: THB Art (palette index grid, 0 empty) — trim to content.
  const t = a.trim()
  const w = t.w, h = t.h
  const px = Array.from(t.px)
  const ax = w >> 1
  const ay = anchor === 'bottom' ? h - 1 : h >> 1
  addFrame(name, w, h, ax, ay, px)
}
function fromHexGrid(name, gridRows, palette) {
  // gridRows: array of strings, palette: char -> '#hex'
  const h = gridRows.length
  const w = gridRows[0].length
  const px = new Array(w * h).fill(0)
  for (let y = 0; y < h; y++)
    for (let x = 0; x < w; x++) {
      const ch = gridRows[y][x]
      if (ch === '.' || ch === ' ') continue
      px[y * w + x] = idxOf(palette[ch])
    }
  addFrame(name, w, h, w >> 1, h - 1, px)
}

// ---- building sprites (THB) -------------------------------------------------
const look = (fw, roof) => ({
  kind: 'x', fw, fh: fw, variant: 0, night: 0, tier: 4, era: 5,
  state: '', land: '', roof,
})
fromArt('bldg_keep_l3', towers.castle(look(6)))
fromArt('bldg_keep_l2', homes.manor(look(5)))
fromArt('bldg_keep_l1', homes.townhouse(look(3)))
for (const roof of ['tile', 'slate', 'moss', 'straw', 'plum', 'copper']) {
  const a = roof === 'straw' ? homes.thatchCottage(look(2, 'straw')) : roof === 'moss' ? homes.timberCottage(look(2)) : homes.stoneCottage(look(2))
  fromArt(`bldg_house_${roof}`, a)
}
fromArt('bldg_temple', faith.temple(look(5)))
fromArt('bldg_well', props.well(look(1)))
fromArt('bldg_market', farm.market(look(4)))
fromArt('bldg_granary', farm.granary(look(3)))
fromArt('bldg_barn', farm.barn(look(4)))
fromArt('bldg_stable', farm.stable(look(3)))
fromArt('bldg_windmill', towers.windmill(look(3)))
fromArt('wall_stone', towers.townWall(look(1)))
fromArt('wall_gate', towers.gate(look(1)))
fromArt('wall_tower', towers.tower(look(2)))

// ---- villagers (THB figureCell, medieval era = 5) ---------------------------
for (const sex of ['male', 'female']) {
  for (let f = 0; f < 4; f++) {
    const cell = figureCell(sex, 'adult', 1, 5, 0, f)
    // Crop to content; anchor at the feet (bottom row).
    const { HUMAN_ATLAS_CELL: CELL } = await import(THB + 'render/character-visuals.ts')
    let x0 = 99, x1 = -1, y0 = 99, y1 = -1
    for (const k of cell.keys()) {
      const x = k % CELL, y = Math.floor(k / CELL)
      if (x < x0) x0 = x
      if (x > x1) x1 = x
      if (y < y0) y0 = y
      if (y > y1) y1 = y
    }
    const w = x1 - x0 + 1, h = y1 - y0 + 1
    const px = new Array(w * h).fill(0)
    for (const [k, hex] of cell) {
      px[(Math.floor(k / CELL) - y0) * w + (k % CELL) - x0] = idxOf(hex)
    }
    addFrame(`vill_${sex[0]}_${f}`, w, h, w >> 1, h - 1, px)
  }
}

// ---- animals ----------------------------------------------------------------
const fakeCtx = () => {
  const puts = []
  return {
    puts,
    fillStyle: '',
    fillRect(x, y, w, h) {
      for (let dy = 0; dy < h; dy++)
        for (let dx = 0; dx < w; dx++) puts.push([Math.round(x) + dx, Math.round(y) + dy, this.fillStyle])
    },
  }
}
// Small hand-drawn atlas sprites go through a recorded canvas context.
function thbSmallFauna(name) {
  const ctx = fakeCtx()
  paintFaunaGrid(ctx, name, 32, 32)
  let x0 = 999, x1 = -1, y0 = 999, y1 = -1
  for (const [x, y] of ctx.puts.map((p) => [p[0], p[1]])) {
    if (x < x0) x0 = x
    if (x > x1) x1 = x
    if (y < y0) y0 = y
    if (y > y1) y1 = y
  }
  const w = x1 - x0 + 1, h = y1 - y0 + 1
  const px = new Array(w * h).fill(0)
  for (const [x, y, hex] of ctx.puts) px[(y - y0) * w + (x - x0)] = idxOf(hex)
  return { w, h, px }
}
const deerPose = thbSmallFauna('deer')
addFrame('deer_0', deerPose.w, deerPose.h, deerPose.w >> 1, deerPose.h - 1, [...deerPose.px])
for (let f = 1; f < 4; f++) {
  addFrame(`deer_${f}`, deerPose.w, deerPose.h, deerPose.w >> 1, deerPose.h - 1, [...deerPose.px])
}
const wolfPose = thbSmallFauna('wolf')
addFrame('wolf_0', wolfPose.w, wolfPose.h, wolfPose.w >> 1, wolfPose.h - 1, [...wolfPose.px])
for (let f = 1; f < 4; f++) {
  addFrame(`wolf_${f}`, wolfPose.w, wolfPose.h, wolfPose.w >> 1, wolfPose.h - 1, [...wolfPose.px])
}
const birdA = thbSmallFauna('bird')
addFrame('bird_0', birdA.w, birdA.h, birdA.w >> 1, birdA.h - 1, [...birdA.px])
const birdB = thbSmallFauna('goldBird')
addFrame('bird_1', birdB.w, birdB.h, birdB.w >> 1, birdB.h - 1, [...birdB.px])
// Sheep/cow/horse/chicken: the large pixel-fauna set, multi-frame.
for (const [kind, nFrames] of [['sheep', 4], ['cow', 4], ['horse', 4], ['chicken', 4]]) {
  for (let f = 0; f < nFrames; f++) {
    const ctx = fakeCtx()
    drawPixelFauna(ctx, kind, 64, 64, 1, false, f) // centred at 64,64; crop after
    let x0 = 999, x1 = -1, y0 = 999, y1 = -1
    for (const [x, y] of ctx.puts.map((p) => [p[0], p[1]])) {
      if (x < x0) x0 = x
      if (x > x1) x1 = x
      if (y < y0) y0 = y
      if (y > y1) y1 = y
    }
    const w = x1 - x0 + 1, h = y1 - y0 + 1
    const px = new Array(w * h).fill(0)
    for (const [x, y, hex] of ctx.puts) px[(y - y0) * w + (x - x0)] = idxOf(hex)
    addFrame(`${kind}_${f}`, w, h, w >> 1, h - 1, px)
  }
}

// ---- our own sprites, in THB style (Apollo palette + ink outline) -----------
// A small kit on top of THB's Art so our drawings obey the same rules.
function grid(w, h) {
  return new Art(w, h)
}
const L = {
  // shared legend letters (Apollo palette indexes)
  ink: INK,
  skin: C.tan4, skin2: C.tan3, skin3: C.tan2,
  steel: C.grey8, steel2: C.grey7, steel3: C.grey5,
  wood: C.tan2, wood2: C.tan1, wood0: C.gold0,
  gold: C.gold4, gold2: C.gold3,
  leaf: C.green3, leaf2: C.green2, leaf0: C.green1,
  stone: C.grey8, stone2: C.grey7, stone3: C.grey5, stone0: C.grey4,
  snow: C.grey9,
  red: C.red4, red2: C.red3,
  hide: C.tan3, hide2: C.tan2, hide0: C.gold0,
}

function soldier(kind, frame, tabard, tabard2) {
  // 10 wide × 16 tall, feet on the bottom row. Tabard pair from the nation.
  const a = grid(11, 17)
  const p = (x, y, c) => a.set(x, y, c)
  const step = frame === 1 ? 1 : frame === 3 ? -1 : 0
  const atk = frame === 4
  // legs
  const legC = kind === 'cav' ? L.hide : L.hide2
  p(4, 15, legC); p(6, 15, legC)
  p(4, 14 - (step > 0 ? 1 : 0), L.wood); p(6, 14 - (step < 0 ? 1 : 0), L.wood)
  p(4, 13, L.wood2); p(6, 13, L.wood2)
  // body: tabard
  p(3, 12, tabard2); p(4, 12, tabard); p(5, 12, tabard); p(6, 12, tabard); p(7, 12, tabard2)
  for (let y = 11; y >= 8; y--) {
    p(3, y, tabard2); p(4, y, tabard); p(5, y, tabard); p(6, y, tabard); p(7, y, tabard2)
  }
  p(3, 8, L.hide0); p(4, 8, L.hide0); p(6, 8, L.hide0); p(7, 8, L.hide0) // belt shadow
  // head
  p(4, 7, L.skin2); p(5, 7, L.skin); p(6, 7, L.skin3)
  p(4, 6, L.skin2); p(5, 6, L.skin); p(6, 6, L.skin3)
  p(5, 5, L.skin)
  p(5, 6, L.ink) // eye
  // helm
  p(4, 4, L.steel); p(5, 4, L.steel2); p(6, 4, L.steel3)
  p(3, 5, L.steel); p(7, 5, L.steel3)
  switch (kind) {
    case 'sword':
      if (atk) { p(9, 8, L.steel); p(9, 7, L.steel); p(8, 6, L.steel2); p(9, 5, L.steel); p(9, 4, L.steel2) }
      else { p(9, 12, L.wood); p(9, 11, L.steel); p(9, 10, L.steel2); p(9, 9, L.steel); p(9, 8, L.steel2); p(9, 7, L.steel); p(9, 6, L.steel2); p(8, 5, L.steel) }
      p(2, 7, tabard); p(1, 8, tabard2) // shield
      p(2, 8, tabard2); p(2, 9, tabard); p(1, 10, tabard2)
      break
    case 'spear':
      p(9, 15, L.wood); p(9, 14, L.wood); p(9, 13, L.wood2); p(9, 12, L.wood2); p(9, 11, L.wood)
      p(9, 10, L.wood); p(9, 9, L.wood2); p(9, 8, L.wood); p(9, 7, L.wood2); p(9, 6, L.wood)
      p(9, 5, L.steel); p(9, 4, L.steel2); p(8, 5, L.steel); p(10, 5, L.steel)
      if (atk) { p(9, 3, L.steel); p(9, 2, L.steel2) }
      break
    case 'archer':
      p(1, 6, L.wood); p(2, 7, L.wood); p(2, 8, L.wood); p(2, 9, L.wood); p(2, 10, L.wood); p(3, 11, L.wood)
      p(1, 7, L.gold); p(1, 8, L.gold2); p(1, 9, L.gold2) // bow string side
      if (atk) { p(4, 8, L.steel); p(5, 8, L.gold2); p(6, 8, L.gold2); p(7, 8, L.steel) } // drawn arrow
      p(4, 4, tabard) // cap instead of full helm
      p(4, 4, L.leaf); p(5, 4, L.leaf2)
      break
    case 'settler':
      // no helm: straw hat
      p(3, 5, L.gold); p(4, 5, L.gold); p(5, 5, L.gold2); p(6, 5, L.gold); p(7, 5, L.gold)
      p(4, 4, L.gold2); p(5, 4, L.gold2); p(6, 4, L.gold)
      break
    default:
      break
  }
  a.outline(INK)
  return a.trim()
}

function cavalry(frame, tabard, tabard2) {
  // 18 wide × 16 tall: horse + rider. THB style: raised neck, long legs.
  const a = grid(19, 17)
  const p = (x, y, c) => a.set(x, y, c)
  const gallop = frame === 1 ? 1 : frame === 3 ? -1 : 0
  const atk = frame === 4
  // horse body
  for (let x = 3; x <= 13; x++) { p(x, 10, L.hide); p(x, 11, L.hide2) }
  p(3, 11, L.hide0)
  // neck & head
  p(13, 9, L.hide); p(14, 8, L.hide); p(15, 7, L.hide2)
  p(14, 6, L.hide2); p(15, 6, L.hide); p(16, 7, L.ink) // muzzle
  p(14, 7, L.hide)
  p(15, 5, L.hide2) // ear
  // mane
  p(13, 8, L.hide0); p(14, 7, L.hide0); p(15, 6, L.hide0)
  // tail
  p(2, 9, L.hide0); p(1, 10, L.hide0); p(2, 11, L.hide0)
  // legs
  const legs = [[4, 0], [6, gallop], [10, -gallop], [12, 0]]
  for (const [lx, off] of legs) {
    p(lx, 12, L.hide2); p(lx, 13, L.hide2); p(lx, 14, L.ink)
    if (off) p(lx, 12, L.hide2), p(lx + off, 13, L.hide2)
  }
  // rider
  p(7, 9, tabard); p(8, 9, tabard); p(8, 10, tabard2); p(7, 10, tabard2)
  p(7, 8, tabard); p(8, 8, tabard)
  p(7, 7, tabard2); p(8, 7, tabard)
  p(8, 6, L.skin); p(7, 6, L.skin2)
  p(8, 5, L.skin)
  p(7, 5, L.steel); p(8, 4, L.steel2); p(7, 4, L.steel) // helm
  p(8, 6, L.ink)
  // lance
  if (atk) { p(11, 4, L.wood); p(12, 3, L.wood); p(13, 2, L.steel); p(14, 1, L.steel2) }
  else { p(11, 9, L.wood); p(12, 8, L.wood); p(13, 7, L.wood); p(14, 6, L.wood); p(15, 5, L.steel); p(16, 4, L.steel2) }
  a.outline(INK)
  return a.trim()
}

function ram(frame) {
  // 17×11: a timbered roof on wheels over a log.
  const a = grid(18, 12)
  const p = (x, y, c) => a.set(x, y, c)
  const swing = frame === 4 ? 2 : frame === 2 ? 1 : 0
  // roof
  for (let x = 2; x <= 14; x++) { p(x, 2, L.wood); p(x, 3, L.wood2) }
  p(2, 2, L.hide0); p(14, 2, L.hide0)
  // posts
  p(3, 4, L.wood2); p(14, 4, L.wood2); p(3, 5, L.wood); p(14, 5, L.wood)
  // log
  for (let x = 2; x <= 15; x++) p(x, 7 + swing, x < 3 || x > 14 ? L.wood0 : L.wood)
  p(1, 7 + swing, L.steel3) // head
  // wheels
  p(4, 9, L.wood0); p(5, 9, L.wood2); p(13, 9, L.wood0); p(12, 9, L.wood2)
  p(4, 10, L.ink); p(13, 10, L.ink)
  a.outline(INK)
  return a.trim()
}

function catapult(frame) {
  // 19×13: frame, throwing arm, wheels, boulder cradle.
  const a = grid(20, 14)
  const p = (x, y, c) => a.set(x, y, c)
  const thrown = frame === 4
  // base beams
  for (let x = 3; x <= 16; x++) { p(x, 10, L.wood2); p(x, 11, L.wood) }
  // upright
  for (let y = 4; y <= 9; y++) p(11, y, L.wood)
  // arm
  if (thrown) {
    for (let i = 0; i < 7; i++) p(12 + i, 9 - i, L.wood)
    p(19, 2, L.stone2) // released stone
  } else {
    for (let i = 0; i < 6; i++) p(5 + i, 4 + i, L.wood)
    p(5, 4, L.wood)
    p(4, 5, L.stone2); p(5, 5, L.stone3); p(4, 6, L.stone3) // cradled stone
  }
  // wheels
  p(4, 12, L.wood0); p(5, 12, L.wood2); p(15, 12, L.wood0); p(14, 12, L.wood2)
  p(4, 13, L.ink); p(15, 13, L.ink)
  a.outline(INK)
  return a.trim()
}

// Nation tabard pairs: banner colour + its shade.
const NATION_BANNERS = [3, 29, 10, 44, 23, 11, 33, 8, 22, 4, 41] // 10 presets + grey
const KINDS = ['sword', 'spear', 'archer', 'cav', 'ram', 'catapult', 'settler']
for (let slot = 0; slot <= 10; slot++) {
  const b = NATION_BANNERS[slot]
  const tabard = idxOf('#' + PALETTE_HEX[b - 1])
  const shade = Math.max(1, b - 1)
  const tabard2 = idxOf('#' + PALETTE_HEX[shade - 1])
  for (const kind of KINDS) {
    for (let f = 0; f < 5; f++) {
      let a
      if (kind === 'cav') a = cavalry(f, tabard, tabard2)
      else if (kind === 'ram') a = ram(f)
      else if (kind === 'catapult') a = catapult(f)
      else a = soldier(kind, f, tabard, tabard2)
      const t = a.trim()
      addFrame(`u${slot}_${kind}_${f}`, t.w, t.h, t.w >> 1, t.h - 1, Array.from(t.px))
    }
  }
  // banner on a pole
  {
    const a = grid(9, 17)
    const p = (x, y, c) => a.set(x, y, c)
    for (let y = 1; y <= 15; y++) p(4, y, L.wood)
    p(3, 16, L.steel3); p(4, 16, L.steel3); p(5, 16, L.steel3)
    p(4, 0, L.gold)
    // pennant
    p(5, 1, tabard); p(6, 1, tabard); p(7, 1, tabard2)
    p(5, 2, tabard); p(6, 2, tabard); p(7, 2, tabard2)
    p(5, 3, tabard2); p(6, 3, tabard2)
    p(5, 4, tabard2)
    a.outline(INK)
    const t = a.trim()
    addFrame(`banner_${slot}`, t.w, t.h, t.w >> 1, t.h - 1, Array.from(t.px))
  }
}

// ---- walls we draw ourselves -------------------------------------------------
{
  // palisade: upright logs
  const a = grid(10, 11)
  const p = (x, y, c) => a.set(x, y, c)
  for (const lx of [1, 4, 7]) {
    for (let y = 3; y <= 9; y++) p(lx, y, L.wood)
    p(lx + 1, y0_fix(y_loop()), 0)
  }
  function y_loop() { return 0 }
  function y0_fix(v) { return 0 }
  for (const lx of [1, 4, 7]) {
    for (let y = 3; y <= 9; y++) a.set(lx, y, L.wood)
    a.set(lx, 3, L.wood2)
    a.set(lx, 2, L.wood2)
  }
  a.set(2, 6, L.wood2); a.set(5, 6, L.wood2); a.set(8, 6, L.wood2)
  a.outline(INK)
  const t = a.trim()
  addFrame('wall_palisade', t.w, t.h, t.w >> 1, t.h - 1, Array.from(t.px))
}
{
  // breach: scattered rubble
  const a = grid(10, 8)
  const p = (x, y, c) => a.set(x, y, c)
  p(1, 5, L.stone); p(2, 5, L.stone2); p(3, 6, L.stone3)
  p(5, 5, L.stone2); p(6, 6, L.stone3); p(7, 5, L.stone)
  p(2, 6, L.stone3); p(6, 7, L.stone0)
  p(4, 4, L.stone); p(5, 4, L.stone3)
  p(1, 7, L.stone0); p(8, 7, L.stone0)
  a.outline(INK)
  const t = a.trim()
  addFrame('wall_breach', t.w, t.h, t.w >> 1, t.h - 1, Array.from(t.px))
}
{
  // bridge: planks + rails
  const a = grid(10, 10)
  const p = (x, y, c) => a.set(x, y, c)
  for (let x = 1; x <= 8; x++) {
    p(x, 6, L.wood)
    p(x, 7, L.wood2)
    if (x % 3 === 1) p(x, 5, L.wood2)
  }
  p(1, 4, L.wood); p(1, 5, L.wood); p(8, 4, L.wood); p(8, 5, L.wood)
  p(1, 3, L.wood2); p(8, 3, L.wood2)
  a.outline(INK)
  const t = a.trim()
  addFrame('bridge', t.w, t.h, t.w >> 1, t.h - 1, Array.from(t.px))
}

// ---- decor (trees & ground) --------------------------------------------------
{
  const pine = grid(11, 14)
  const P = (x, y, c) => pine.set(x + 1, y, c)
  const p = P
  // two stacked tiers
  p(4, 1, L.leaf2)
  for (let x = 3; x <= 5; x++) p(x, 2, L.leaf2)
  p(2, 3, L.leaf); p(3, 3, L.leaf2); p(4, 3, L.leaf); p(5, 3, L.leaf2); p(6, 3, L.leaf)
  for (let x = 1; x <= 7; x++) p(x, 4, x < 4 ? L.leaf : L.leaf2)
  p(0, 5, L.leaf); for (let x = 1; x <= 7; x++) p(x, 5, x < 4 ? L.leaf : L.leaf2); p(8, 5, L.leaf2)
  p(4, 6, L.leaf2); p(5, 6, L.leaf2)
  for (let x = 2; x <= 7; x++) p(x, 7, x < 5 ? L.leaf : L.leaf2)
  p(1, 8, L.leaf); for (let x = 2; x <= 7; x++) p(x, 8, x < 5 ? L.leaf : L.leaf2)
  p(4, 9, L.leaf2); p(5, 9, L.leaf2)
  for (let x = 3; x <= 6; x++) p(x, 10, L.leaf2)
  // trunk
  p(4, 11, L.wood); p(4, 12, L.wood2); p(4, 13, L.wood0)
  pine.outline(INK)
  const t = pine.trim()
  addFrame('tree_pine', t.w, t.h, t.w >> 1, t.h - 1, Array.from(t.px))
}
{
  const oak = grid(11, 13)
  const p = (x, y, c) => oak.set(x, y, c)
  // crown of three clumps
  const clump = (cx, cy) => {
    p(cx, cy, L.leaf)
    p(cx - 1, cy + 1, L.leaf); p(cx, cy + 1, L.leaf2); p(cx + 1, cy + 1, L.leaf)
    p(cx - 1, cy + 2, L.leaf2); p(cx, cy + 2, L.leaf2); p(cx + 1, cy + 2, L.leaf2)
    p(cx, cy + 3, L.leaf2)
  }
  clump(3, 1); clump(7, 2); clump(5, 4)
  p(5, 8, L.leaf2)
  p(5, 9, L.wood); p(5, 10, L.wood2); p(5, 11, L.wood0); p(4, 12, L.wood0); p(6, 12, L.wood0)
  oak.outline(INK)
  const t = oak.trim()
  addFrame('tree_oak', t.w, t.h, t.w >> 1, t.h - 1, Array.from(t.px))
}
{
  const a = grid(7, 6)
  a.set(2, 2, L.leaf2); a.set(3, 1, L.leaf); a.set(4, 2, L.leaf2)
  a.set(1, 3, L.leaf); a.set(2, 3, L.leaf2); a.set(3, 3, L.leaf2); a.set(4, 3, L.leaf); a.set(5, 3, L.leaf2)
  a.set(2, 4, L.leaf2); a.set(4, 4, L.leaf2)
  a.outline(INK)
  const t = a.trim()
  addFrame('shrub', t.w, t.h, t.w >> 1, t.h - 1, Array.from(t.px))
}
{
  const a = grid(8, 7)
  const p = (x, y, c) => a.set(x, y, c)
  p(3, 2, L.stone); p(4, 2, L.stone2); p(5, 2, L.stone3)
  p(2, 3, L.stone2); p(3, 3, L.stone); p(4, 3, L.stone2); p(5, 3, L.stone3); p(6, 3, L.stone2)
  p(2, 4, L.stone3); p(3, 4, L.stone2); p(5, 4, L.stone3); p(6, 4, L.stone0)
  p(1, 5, L.stone0); p(4, 5, L.stone3); p(7, 5, L.stone0)
  a.outline(INK)
  const t = a.trim()
  addFrame('rock', t.w, t.h, t.w >> 1, t.h - 1, Array.from(t.px))
}
{
  const a = grid(7, 4)
  const p = (x, y, c) => a.set(x, y, c)
  for (const [x, c] of [[1, C.red5], [3, C.gold5], [5, C.red5]]) {
    p(x, 1, c)
    p(x, 2, L.leaf2)
  }
  p(2, 3, L.leaf2); p(4, 3, L.leaf2)
  a.outline(INK)
  const t = a.trim()
  addFrame('flowers', t.w, t.h, t.w >> 1, t.h - 1, Array.from(t.px))
}
{
  const a = grid(7, 8)
  const p = (x, y, c) => a.set(x, y, c)
  for (const x of [1, 3, 5]) {
    p(x, 1, L.leaf2); p(x, 2, L.leaf2); p(x, 3, L.leaf2); p(x, 4, L.leaf2)
    p(x, 5, L.leaf)
    p(x + 1, 3, L.leaf)
  }
  p(2, 6, L.leaf0); p(4, 6, L.leaf0)
  a.outline(INK)
  const t = a.trim()
  addFrame('reeds', t.w, t.h, t.w >> 1, t.h - 1, Array.from(t.px))
}

// ---- effects -----------------------------------------------------------------
{
  const a = grid(8, 2)
  a.set(0, 0, L.wood); a.set(1, 0, L.wood2); a.set(2, 0, L.wood2); a.set(3, 0, L.wood2); a.set(4, 0, L.wood2); a.set(5, 0, L.wood); a.set(6, 0, L.wood)
  a.set(7, 0, L.steel); a.set(7, 1, L.steel2)
  a.set(0, 1, L.snow); a.set(1, 1, L.snow)
  const t = a.trim()
  addFrame('arrow', t.w, t.h, 0, t.h >> 1, Array.from(t.px))
}
{
  const a = grid(6, 6)
  const p = (x, y, c) => a.set(x, y, c)
  p(2, 1, L.stone); p(3, 1, L.stone2); p(1, 2, L.stone); p(2, 2, L.stone2); p(3, 2, L.stone3); p(4, 2, L.stone3)
  p(2, 3, L.stone2); p(3, 3, L.stone3); p(4, 3, L.stone3)
  p(1, 4, L.stone0); p(3, 4, L.stone0); p(5, 4, L.stone0)
  p(2, 5, L.stone0); p(4, 5, L.stone0)
  a.outline(INK)
  const t = a.trim()
  addFrame('rock_shot', t.w, t.h, t.w >> 1, t.h - 1, Array.from(t.px))
}
for (let v = 0; v < 2; v++) {
  const a = grid(7, 4)
  const p = (x, y, c) => a.set(x, y, c)
  p(1, 2, C.red3); p(2, 1, C.red2); p(3, 2, C.red3); p(4, 1, C.red2); p(5, 2, C.red3)
  p(2, 2, C.red1); p(4, 2, C.red1)
  if (v) { p(1, 3, C.red1); p(6, 3, C.red2); p(3, 3, C.red1) }
  p(0, 3, C.red1)
  const t = a.trim()
  addFrame(`blood${v}`, t.w, t.h, t.w >> 1, t.h - 1, Array.from(t.px))
}
{
  const a = grid(9, 6)
  const p = (x, y, c) => a.set(x, y, c)
  for (let x = 1; x <= 7; x++) {
    if (x % 2 === 0) { p(x, 3, C.grey6); p(x, 4, C.grey6) }
    else p(x, 4, C.grey5)
  }
  p(2, 2, C.grey6); p(6, 2, C.grey5)
  p(1, 5, C.grey5); p(4, 5, C.grey6); p(7, 5, C.grey5)
  const t = a.trim()
  addFrame('scorch', t.w, t.h, t.w >> 1, t.h - 1, Array.from(t.px))
}
{
  // corpse (unit): a fallen figure seen from above-side
  const a = grid(12, 6)
  const p = (x, y, c) => a.set(x, y, c)
  p(2, 3, L.skin2); p(1, 3, L.skin) // head
  p(3, 3, L.hide2); p(4, 3, L.hide2); p(5, 3, L.hide2); p(6, 3, L.hide0); p(7, 3, L.hide2); p(8, 3, L.hide2) // body
  p(4, 2, L.wood); p(5, 2, L.wood) // arm
  p(4, 4, L.wood2); p(6, 4, L.wood2) // legs
  p(9, 3, L.wood); p(10, 3, L.steel2) // dropped weapon
  a.outline(INK)
  const t = a.trim()
  addFrame('corpse_unit', t.w, t.h, t.w >> 1, t.h - 1, Array.from(t.px))
}
{
  const a = grid(9, 5)
  const p = (x, y, c) => a.set(x, y, c)
  p(2, 2, L.hide2); p(3, 2, L.hide); p(4, 2, L.hide2); p(5, 2, L.hide2)
  p(1, 2, L.hide2)
  p(3, 3, L.hide2); p(5, 3, L.wood2)
  p(7, 3, L.wood0)
  a.outline(INK)
  const t = a.trim()
  addFrame('corpse_animal', t.w, t.h, t.w >> 1, t.h - 1, Array.from(t.px))
}
for (let f = 0; f < 3; f++) {
  const a = grid(9, 8)
  const p = (x, y, c) => a.set(x, y, c)
  const tall = f === 0 ? 0 : f === 1 ? -1 : 1
  // logs
  p(1, 6, L.wood); p(2, 6, L.wood2); p(3, 6, L.wood); p(4, 6, L.wood2); p(5, 6, L.wood); p(6, 6, L.wood2)
  p(1, 7, L.wood0); p(6, 7, L.wood0)
  // flame
  const fl = 5 - Math.abs(tall)
  p(3, 2 + tall, C.gold5); p(4, 1 + tall, C.gold4)
  p(2, 4, C.gold4); p(3, 4, C.gold5); p(4, 4, C.gold4); p(5, 4, C.gold3)
  p(3, 5, C.gold4); p(4, 5, C.gold3); p(5, 5, C.gold4)
  if (f === 2) { p(2, 3, C.red3); p(6, 5, C.red3) }
  if (f === 1) p(6, 4, C.red3)
  a.outline(INK)
  const t = a.trim()
  addFrame(`campfire${f}`, t.w, t.h, t.w >> 1, t.h - 1, Array.from(t.px))
}

// ---- emit --------------------------------------------------------------------
mkdirSync(OUT, { recursive: true })
const doc = {
  palette: palList,
  frames: frames.map((f) => ({ name: f.name, w: f.w, h: f.h, ax: f.ax, ay: f.ay, px: f.px })),
}
writeFileSync(join(OUT, 'sprites.json'), JSON.stringify(doc))
// ASCII preview for review.
const CH = ' .:-=+*#%@abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ'
const lines = []
for (const f of doc.frames) {
  lines.push(`## ${f.name}  (${f.w}x${f.h}, anchor ${f.ax},${f.ay})`)
  for (let y = 0; y < f.h; y++) {
    let row = ''
    for (let x = 0; x < f.w; x++) {
      const p = f.px[y * f.w + x]
      row += p === 0 ? ' ' : p === INK ? '#' : CH[(p % 60) + 4] || '#'
    }
    lines.push('|' + row + '|')
  }
  lines.push('')
}
writeFileSync(join(OUT, 'art-preview.txt'), lines.join('\n'))
console.log(`wrote ${doc.frames.length} frames, palette ${doc.palette.length}`)
console.log(`bytes: sprites.json=${statSync(join(OUT, 'sprites.json')).size}`)
